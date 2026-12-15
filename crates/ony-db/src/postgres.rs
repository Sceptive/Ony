// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! PostgreSQL, through tokio-postgres.
//!
//! The session owns a single-threaded tokio runtime on its connection's thread and blocks on
//! it for each request, so nothing async leaves this file. A PostgreSQL session cannot move to
//! another database, so the session keeps one connection per database, opened the first time
//! that database is used and kept until the session closes.
//!
//! SQL runs through the simple query protocol, which is the one that takes a batch of
//! statements as it is typed. It sends every value as text and names the columns without
//! their types, so values arrive as [`Value::Text`] (or NULL) and columns with no type name.
//!
//! A read-only connection sets every session it opens to read-only transactions, which the
//! server enforces; the read-only check stops `SET … READ WRITE` from undoing it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use futures_util::{pin_mut, StreamExt};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{verify_tls12_signature, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use tokio::runtime::Runtime;
use tokio_postgres::config::SslMode;
use tokio_postgres::error::SqlState;
use tokio_postgres::tls::MakeTlsConnect;
use tokio_postgres::{AsyncMessage, CancelToken, Client, Config, NoTls, SimpleQueryMessage, Socket};
use tokio_postgres_rustls::MakeRustlsConnect;

use crate::{CancelHandle, Column, Event, Object, ObjectKind, Run, RunError, Session, Target, Tls, Value, BATCH};

/// PostgreSQL's own port.
pub const DEFAULT_PORT: u16 = 5432;
/// How long connecting is given before it fails.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// How the session encrypts: not at all, or with rustls set up once for the session.
#[derive(Clone)]
enum Transport {
    Plain,
    Rustls(MakeRustlsConnect),
}

pub(crate) struct PgSession {
    rt: Runtime,
    target: Target,
    transport: Transport,
    /// The database the session started in, which a run without one uses.
    home: String,
    clients: HashMap<String, Client>,
    /// What the connection tasks heard from the server between rows (NOTICE, WARNING).
    notices: mpsc::Receiver<String>,
    notices_tx: mpsc::Sender<String>,
    /// The connection of the run under way, for a cancel from another thread.
    running: Arc<Mutex<Option<CancelToken>>>,
    cancelled: Arc<AtomicBool>,
    /// The SHA-256 of the certificate the server showed, when it is trusted as it is.
    seen: Arc<Mutex<Option<String>>>,
}

impl PgSession {
    pub(crate) fn open(target: &Target) -> Result<PgSession, String> {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
        let seen = Arc::new(Mutex::new(None));
        let transport = match target.tls {
            Tls::Off => Transport::Plain,
            Tls::Require | Tls::Prefer => Transport::Rustls(MakeRustlsConnect::new(rustls_config(
                target.trust_server_certificate.then(|| (target.pinned_certificate.clone(), seen.clone())),
            )?)),
        };
        let (notices_tx, notices) = mpsc::channel();
        let mut session = PgSession {
            rt,
            target: target.clone(),
            transport,
            home: String::new(),
            clients: HashMap::new(),
            notices,
            notices_tx,
            running: Arc::new(Mutex::new(None)),
            cancelled: Arc::new(AtomicBool::new(false)),
            seen,
        };
        let client = session.connect(&target.database)?;
        // With no database named, the server picks one (the user's own name); ask which.
        let home: String =
            session.rt.block_on(client.query_one("SELECT current_database()", &[])).map_err(|e| describe(&e))?.get(0);
        session.home = home.clone();
        session.clients.insert(home, client);
        Ok(session)
    }

    fn config(&self, database: &str) -> Config {
        let t = &self.target;
        let mut config = Config::new();
        config
            .host(&t.host)
            // Each `port` adds one, so a tunnel's replaces the server's rather than following it.
            .port(t.local_port.unwrap_or(if t.port == 0 { DEFAULT_PORT } else { t.port }))
            .user(&t.user)
            .application_name("Ony")
            .connect_timeout(CONNECT_TIMEOUT)
            .ssl_mode(match t.tls {
                Tls::Require => SslMode::Require,
                Tls::Prefer => SslMode::Prefer,
                Tls::Off => SslMode::Disable,
            });
        if !t.password.is_empty() {
            config.password(&t.password);
        }
        // Through a tunnel: dial its local end; `host` stays the name TLS checks.
        if t.local_port.is_some() {
            config.hostaddr(std::net::Ipv4Addr::LOCALHOST.into());
        }
        if !database.is_empty() {
            config.dbname(database);
        }
        config
    }

    /// A new connection to `database` (the server's choice when empty), with its task running
    /// on the session's runtime.
    fn connect(&self, database: &str) -> Result<Client, String> {
        let config = self.config(database);
        let client = match &self.transport {
            Transport::Plain => self.start(config, NoTls)?,
            Transport::Rustls(tls) => self.start(config, tls.clone())?,
        };
        if self.target.read_only {
            self.rt
                .block_on(client.batch_execute("SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY"))
                .map_err(|e| describe(&e))?;
        }
        Ok(client)
    }

    fn start<T>(&self, config: Config, tls: T) -> Result<Client, String>
    where
        T: MakeTlsConnect<Socket> + Send + 'static,
        T::Stream: Send + Unpin + 'static,
    {
        let (client, mut connection) = self.rt.block_on(config.connect(tls)).map_err(|e| describe(&e))?;
        let notices = self.notices_tx.clone();
        // The connection does the talking; it runs while the session blocks on the runtime.
        self.rt.spawn(async move {
            loop {
                match futures_util::future::poll_fn(|cx| connection.poll_message(cx)).await {
                    Some(Ok(AsyncMessage::Notice(n))) => {
                        let _ = notices.send(format!("{}: {}", n.severity(), n.message()));
                    }
                    Some(Ok(_)) => {}
                    Some(Err(_)) | None => break,
                }
            }
        });
        Ok(client)
    }

    /// The connection to `database` (the session's own when empty), opened if need be.
    fn client(&mut self, database: &str) -> Result<&Client, String> {
        let name = if database.is_empty() { self.home.clone() } else { database.to_owned() };
        if !self.clients.contains_key(&name) {
            let client = self.connect(&name)?;
            self.clients.insert(name.clone(), client);
        }
        Ok(&self.clients[&name])
    }

    fn strings(
        &mut self,
        database: &str,
        sql: &str,
        params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
    ) -> Result<Vec<Vec<String>>, String> {
        self.client(database)?;
        let name = if database.is_empty() { &self.home } else { database };
        let client = &self.clients[name];
        let rows = self.rt.block_on(client.query(sql, params)).map_err(|e| describe(&e))?;
        Ok(rows.iter().map(|r| (0..r.len()).map(|i| r.get::<_, String>(i)).collect()).collect())
    }
}

impl Session for PgSession {
    fn databases(&mut self) -> Result<Vec<String>, String> {
        let rows = self.strings(
            "",
            "SELECT datname::text FROM pg_database WHERE datallowconn AND NOT datistemplate \
             AND has_database_privilege(datname, 'CONNECT') ORDER BY datname",
            &[],
        )?;
        Ok(rows.into_iter().map(|mut r| r.remove(0)).collect())
    }

    fn schemas(&mut self, database: &str) -> Result<Vec<String>, String> {
        let rows = self.strings(
            database,
            "SELECT nspname::text FROM pg_namespace \
             WHERE nspname NOT LIKE 'pg\\_%' AND nspname <> 'information_schema' \
             AND has_schema_privilege(oid, 'USAGE') ORDER BY nspname",
            &[],
        )?;
        Ok(rows.into_iter().map(|mut r| r.remove(0)).collect())
    }

    fn objects(&mut self, database: &str, schema: &str) -> Result<Vec<Object>, String> {
        // r: table, p: partitioned table, f: foreign table; v: view, m: materialized view.
        let rows = self.strings(
            database,
            "SELECT c.relname::text, c.relkind::text FROM pg_class c \
             JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE n.nspname = $1 AND c.relkind IN ('r', 'p', 'f', 'v', 'm') AND NOT c.relispartition \
             ORDER BY lower(c.relname), c.relname",
            &[&schema],
        )?;
        Ok(rows
            .into_iter()
            .map(|r| Object {
                kind: if r[1] == "v" || r[1] == "m" { ObjectKind::View } else { ObjectKind::Table },
                name: r[0].clone(),
            })
            .collect())
    }

    fn columns(&mut self, database: &str, schema: &str, table: &str) -> Result<Vec<String>, String> {
        let rows = self.strings(
            database,
            "SELECT a.attname::text FROM pg_attribute a \
             JOIN pg_class c ON c.oid = a.attrelid JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE n.nspname = $1 AND c.relname = $2 AND a.attnum > 0 AND NOT a.attisdropped \
             ORDER BY a.attnum",
            &[&schema, &table],
        )?;
        Ok(rows.into_iter().map(|mut r| r.remove(0)).collect())
    }

    fn run(&mut self, run: &Run, out: &mut dyn FnMut(Event)) -> Result<(), RunError> {
        self.client(&run.database).map_err(RunError::Failed)?;
        let name = if run.database.is_empty() { self.home.clone() } else { run.database.clone() };
        let client = &self.clients[&name];
        let token = client.cancel_token();
        self.cancelled.store(false, Ordering::SeqCst);
        *self.running.lock().unwrap_or_else(|e| e.into_inner()) = Some(token.clone());
        let (transport, notices, cancelled) = (self.transport.clone(), &self.notices, &self.cancelled);
        let result = self.rt.block_on(async {
            let stream = client.simple_query_raw(&run.sql).await.map_err(|e| failure(&e, cancelled))?;
            pin_mut!(stream);
            let mut in_result = false;
            let mut kept = 0;
            let mut truncated = false;
            let mut pending: Vec<Vec<Value>> = Vec::new();
            while let Some(message) = stream.next().await {
                while let Ok(n) = notices.try_recv() {
                    out(Event::Message(n));
                }
                match message {
                    // The cancel Ony sent itself at the limit ends the batch there.
                    Err(e) if truncated && e.code() == Some(&SqlState::QUERY_CANCELED) => break,
                    Err(e) => return Err(failure(&e, cancelled)),
                    Ok(SimpleQueryMessage::RowDescription(columns)) => {
                        in_result = true;
                        kept = 0;
                        truncated = false;
                        out(Event::Columns(
                            columns
                                .iter()
                                .map(|c| Column { name: c.name().to_owned(), type_name: String::new() })
                                .collect(),
                        ));
                    }
                    Ok(SimpleQueryMessage::Row(row)) => {
                        if truncated {
                            continue;
                        }
                        if kept == run.limit {
                            if !pending.is_empty() {
                                out(Event::Rows(std::mem::take(&mut pending)));
                            }
                            out(Event::Truncated { kept });
                            truncated = true;
                            // Reading on would bring the whole result over the network only
                            // to drop it; the server is asked to stop instead.
                            send_cancel(&token, &transport).await;
                            continue;
                        }
                        pending.push(
                            (0..row.len())
                                .map(|i| row.get(i).map_or(Value::Null, |s| Value::Text(s.to_owned())))
                                .collect(),
                        );
                        kept += 1;
                        if pending.len() == BATCH {
                            out(Event::Rows(std::mem::take(&mut pending)));
                        }
                    }
                    Ok(SimpleQueryMessage::CommandComplete(n)) => {
                        if in_result {
                            if !pending.is_empty() {
                                out(Event::Rows(std::mem::take(&mut pending)));
                            }
                            in_result = false;
                        } else {
                            out(Event::Affected(n));
                        }
                    }
                    Ok(_) => {}
                }
            }
            if !pending.is_empty() {
                out(Event::Rows(pending));
            }
            while let Ok(n) = notices.try_recv() {
                out(Event::Message(n));
            }
            Ok(())
        });
        *self.running.lock().unwrap_or_else(|e| e.into_inner()) = None;
        result
    }

    fn certificate(&self) -> Option<String> {
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn cancel_handle(&self) -> CancelHandle {
        let (running, cancelled, transport) = (self.running.clone(), self.cancelled.clone(), self.transport.clone());
        CancelHandle::new(move || {
            let Some(token) = running.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
            cancelled.store(true, Ordering::SeqCst);
            let transport = transport.clone();
            // A cancel is a connection of its own to the server; it is made off the caller's
            // thread, which may be the window's.
            std::thread::spawn(move || {
                if let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() {
                    rt.block_on(send_cancel(&token, &transport));
                }
            });
        })
    }
}

async fn send_cancel(token: &CancelToken, transport: &Transport) {
    let _ = match transport {
        Transport::Plain => token.cancel_query(NoTls).await,
        Transport::Rustls(tls) => token.cancel_query(tls.clone()).await,
    };
}

fn failure(e: &tokio_postgres::Error, cancelled: &AtomicBool) -> RunError {
    if cancelled.load(Ordering::SeqCst) && e.code() == Some(&SqlState::QUERY_CANCELED) {
        RunError::Cancelled
    } else {
        RunError::Failed(describe(e))
    }
}

/// An error as the result panel shows it: the server's message with its detail, hint and
/// SQLSTATE, or the client's own message and what caused it.
fn describe(e: &tokio_postgres::Error) -> String {
    if let Some(db) = e.as_db_error() {
        let mut text = format!("{}: {}", db.severity(), db.message());
        if let Some(d) = db.detail() {
            text.push_str(&format!("\nDETAIL: {d}"));
        }
        if let Some(h) = db.hint() {
            text.push_str(&format!("\nHINT: {h}"));
        }
        text.push_str(&format!("\n(SQLSTATE {})", db.code().code()));
        return text;
    }
    let mut text = e.to_string();
    let mut source = std::error::Error::source(e);
    while let Some(s) = source {
        let s_text = s.to_string();
        if !text.contains(&s_text) {
            text.push_str(": ");
            text.push_str(&s_text);
        }
        source = s.source();
    }
    crate::untrusted_certificate(&text).unwrap_or(text)
}

/// The start of the refusal of a certificate that is not the one remembered, which the window
/// recognises.
pub const CHANGED_CERTIFICATE: &str = "the server's certificate is not the one Ony trusted for this connection";

/// What a trusted certificate is held to: the pinned SHA-256, if any, and where to put the one seen.
type Pin = (Option<String>, Arc<Mutex<Option<String>>>);

/// rustls on aws-lc-rs, trusting the system's certificates, or, when the connection says to
/// trust the server's, the pinned certificate or the first one shown.
fn rustls_config(trust: Option<Pin>) -> Result<ClientConfig, String> {
    // aws-lc-rs, which tiberius brings in for SQL Server anyway, and which unlike ring agrees
    // on post-quantum key exchange (X25519MLKEM768) with a server that offers it.
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let builder = ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?;
    if let Some((pinned, seen)) = trust {
        return Ok(builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(PinnedCertificate { provider, pinned, seen }))
            .with_no_client_auth());
    }
    let mut roots = RootCertStore::empty();
    for cert in rustls_native_certs::load_native_certs().certs {
        let _ = roots.add(cert);
    }
    Ok(builder.with_root_certificates(roots).with_no_client_auth())
}

/// "Trust server certificate": accepts the certificate the connection remembers, or, when it
/// remembers none, whatever the server shows, as the person said to (docs/ONY_SEC_PLAN.md, S6).
/// The connection is still encrypted, and the handshake's signatures are still checked; who the
/// certificate names, and who signed it, are not.
#[derive(Debug)]
struct PinnedCertificate {
    provider: Arc<CryptoProvider>,
    pinned: Option<String>,
    seen: Arc<Mutex<Option<String>>>,
}

/// The SHA-256 of a certificate, in lower-case hex.
pub(crate) fn certificate_sha256(der: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(der).iter().map(|b| format!("{b:02x}")).collect()
}

impl ServerCertVerifier for PinnedCertificate {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let sha = certificate_sha256(end_entity.as_ref());
        if let Some(pinned) = &self.pinned {
            if !pinned.eq_ignore_ascii_case(&sha) {
                return Err(rustls::Error::General(format!(
                    "{CHANGED_CERTIFICATE} (SHA-256 now {sha}, trusted {pinned})"
                )));
            }
        }
        *self.seen.lock().unwrap_or_else(|e| e.into_inner()) = Some(sha);
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}
