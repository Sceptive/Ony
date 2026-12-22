// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! What the managers Ony talks to over HTTPS share: the client, which checks the server's
//! certificate as the system does, and the rule that a server is https unless it is on this
//! machine.

use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How long one request may take.
const TIMEOUT: Duration = Duration::from_secs(60);

static EXTRA_ROOT: Mutex<Option<Vec<u8>>> = Mutex::new(None);

/// For tests: trust this certificate (PEM) instead of the system's, for a test server's own.
#[doc(hidden)]
pub fn trust_only(pem: Option<Vec<u8>>) {
    *EXTRA_ROOT.lock().unwrap_or_else(|e| e.into_inner()) = pem;
}

/// The client: statuses are answers rather than errors, no redirects are followed.
pub(crate) fn agent() -> Result<ureq::Agent, String> {
    use ureq::tls::{Certificate, RootCerts, TlsConfig};
    let roots = match EXTRA_ROOT.lock().unwrap_or_else(|e| e.into_inner()).as_deref() {
        Some(pem) => RootCerts::Specific(Arc::new(vec![Certificate::from_pem(pem).map_err(|e| e.to_string())?])),
        None => RootCerts::PlatformVerifier,
    };
    Ok(ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(TIMEOUT))
        .max_redirects(0)
        .user_agent(format!("Ony/{}", env!("CARGO_PKG_VERSION")))
        .tls_config(TlsConfig::builder().root_certs(roots).build())
        .build()
        .into())
}

/// Why a server's address cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// Not an address.
    Bad,
    /// http, to another machine.
    Insecure,
}

/// The address of a server without a trailing slash: https, or http on this machine, where
/// nothing goes over a network.
pub(crate) fn base(server: &str) -> Result<String, Refused> {
    let base = server.trim().trim_end_matches('/');
    let lower = base.to_ascii_lowercase();
    let local = |rest: &str| {
        let host = rest.split('/').next().unwrap_or("");
        let host =
            host.rsplit_once(':').filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit())).map_or(host, |(h, _)| h);
        matches!(host, "127.0.0.1" | "localhost" | "[::1]")
    };
    match lower.split_once("://") {
        Some(("https", rest)) if !rest.is_empty() => Ok(base.to_owned()),
        Some(("http", rest)) if local(rest) => Ok(base.to_owned()),
        Some(("http", rest)) if !rest.is_empty() => Err(Refused::Insecure),
        _ => Err(Refused::Bad),
    }
}

/// The host (and port) of a server's address, for messages.
pub(crate) fn host(server: &str) -> String {
    let base = server.trim().trim_end_matches('/');
    let rest = base.split_once("://").map_or(base, |(_, r)| r);
    rest.split('/').next().unwrap_or(rest).to_owned()
}
