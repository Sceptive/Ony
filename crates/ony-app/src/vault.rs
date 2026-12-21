// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Passwords from password managers, for the connections that name one
//! (`ExternalCredentialProvider` + `UserViaAPI`, see `ony_vault`).
//!
//! Connecting reads the file's passwords synchronously, in many places (ssh's askpass queue,
//! RDP, VNC, the databases, the web view). So before a connection starts, the workspace asks
//! [`needed`] which of its machines (the connection and its jump hosts) take their password
//! from a manager, reads those in the background ([`fetch`]), keeps them here for the moment
//! the connection starts ([`Held`]), and lets them go as soon as it has. [`password`] is what
//! the connection code reads: the manager's value when one is held for the machine, the
//! file's otherwise.

use std::collections::HashMap;
use std::sync::Mutex;

use ony_core::model::NodeId;
use ony_core::{ConfCons, Document};
use ony_vault::keepassxc::{self, Association};
use ony_vault::{Provider, Reference, Secret};
use zeroize::Zeroizing;

use crate::strings::{t, tf};

/// Values read for connections being started, by the machine's `Id`. Empty between starts.
static HELD: Mutex<Option<HashMap<String, Secret>>> = Mutex::new(None);

/// The manager and the reference a connection names, inheritance followed; `None` when it
/// names none, or one Ony does not read from yet (its password is then the file's).
pub(crate) fn reference(cons: &ConfCons, node: NodeId) -> Option<(Provider, String)> {
    let provider = cons.resolved(node, ony_vault::PROVIDER_ATTRIBUTE, "InheritExternalCredentialProvider")?;
    let provider = Provider::from_attribute(provider)?;
    let text = cons.resolved(node, ony_vault::REFERENCE_ATTRIBUTE, "InheritUserViaAPI").unwrap_or("");
    Some((provider, text.to_owned()))
}

/// Why a password could not be read from a manager.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum VaultError {
    /// The connection names a manager but no entry, or an entry in another form.
    BadReference {
        machine: String,
        provider: Provider,
        text: String,
    },
    /// The file is not connected to the manager (Password managers… in the file menu).
    NotConnected {
        provider: Provider,
    },
    KeePassXc {
        machine: String,
        error: keepassxc::Error,
    },
}

impl VaultError {
    pub(crate) fn provider(&self) -> Provider {
        match self {
            VaultError::BadReference { provider, .. } | VaultError::NotConnected { provider } => *provider,
            VaultError::KeePassXc { .. } => Provider::KeePassXc,
        }
    }

    /// What to tell the person.
    pub(crate) fn message(&self) -> String {
        match self {
            VaultError::BadReference { machine, provider, text } if text.trim().is_empty() => {
                tf("Ony.Vault.NoEntry", &[machine, provider.name()])
            }
            VaultError::BadReference { machine, provider, text } => {
                tf("Ony.Vault.BadReference", &[machine, text, provider.name()])
            }
            VaultError::NotConnected { provider } => tf("Ony.Vault.NotConnected", &[provider.name()]),
            VaultError::KeePassXc { machine, error } => keepassxc_message(error, machine),
        }
    }
}

/// What a KeePassXC error means to the person.
pub(crate) fn keepassxc_message(error: &keepassxc::Error, machine: &str) -> String {
    use keepassxc::Error as E;
    match error {
        E::NotRunning => t("Ony.Vault.KeePassXC.NotRunning").to_owned(),
        E::Untrusted => t("Ony.Vault.KeePassXC.Untrusted").to_owned(),
        E::Locked => t("Ony.Vault.KeePassXC.Locked").to_owned(),
        E::Denied => t("Ony.Vault.KeePassXC.Denied").to_owned(),
        E::NotAssociated => t("Ony.Vault.KeePassXC.NotAssociated").to_owned(),
        E::NotFound => tf("Ony.Vault.KeePassXC.NotFound", &[machine]),
        E::TimedOut => t("Ony.Vault.KeePassXC.TimedOut").to_owned(),
        E::Cancelled => t("Ony.Vault.Stopped").to_owned(),
        E::Protocol(_) | E::Io(_) => tf("Ony.Vault.KeePassXC.Failed", &[&error.to_string()]),
    }
}

/// One password to read: for the machine with `id`, called `machine`.
#[derive(Clone)]
pub(crate) struct Wanted {
    id: String,
    machine: String,
    reference: Reference,
    association: Association,
}

impl std::fmt::Debug for Wanted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Wanted").field("machine", &self.machine).field("reference", &self.reference).finish()
    }
}

impl Wanted {
    pub(crate) fn provider(&self) -> Provider {
        self.reference.provider()
    }
}

/// The KeePassXC association the file keeps, if any.
pub(crate) fn association(doc: &Document) -> Option<Association> {
    let details = doc.password_manager(Provider::KeePassXc.attribute_value())?;
    let v: serde_json::Value = serde_json::from_str(&details).ok()?;
    let (id, key) = (v.get("id")?.as_str()?, v.get("key")?.as_str()?);
    Some(Association { id: id.to_owned(), key: key.to_owned() })
}

/// The association, as the file keeps it.
pub(crate) fn association_details(a: &Association) -> Zeroizing<String> {
    Zeroizing::new(serde_json::json!({ "id": a.id, "key": a.key }).to_string())
}

/// The passwords connecting to `node` needs from managers: its own and its jump hosts'.
/// Machines whose manager Ony does not read from yet are left out (the file's password, or
/// the person, answers for them, as before).
pub(crate) fn needed(doc: &Document, node: NodeId) -> Result<Vec<Wanted>, VaultError> {
    let cons = doc.cons();
    let mut machines = cons.jump_chain(node);
    machines.push(node);
    let mut out = Vec::new();
    for n in machines {
        let Some((provider, text)) = reference(cons, n) else { continue };
        if !provider.supported() {
            continue;
        }
        let Some(x) = cons.get(n) else { continue };
        let machine = x.name().to_owned();
        let reference = Reference::parse(provider, &text).map_err(|_| VaultError::BadReference {
            machine: machine.clone(),
            provider,
            text: text.clone(),
        })?;
        let association = association(doc).ok_or(VaultError::NotConnected { provider })?;
        out.push(Wanted { id: x.id().to_owned(), machine, reference, association });
    }
    Ok(out)
}

/// Reads them, in order. Blocking: KeePassXC may wait for the person to unlock it.
pub(crate) fn fetch(
    wanted: &[Wanted],
    endpoints: &[keepassxc::Endpoint],
    cancelled: keepassxc::Cancelled,
) -> Result<Vec<(String, Secret)>, VaultError> {
    let mut out = Vec::new();
    for w in wanted {
        match &w.reference {
            Reference::KeePassXc { uuid, address } => {
                let login = keepassxc::login(endpoints, &w.association, uuid, address, cancelled)
                    .map_err(|error| VaultError::KeePassXc { machine: w.machine.clone(), error })?;
                out.push((w.id.clone(), login.password));
            }
        }
    }
    Ok(out)
}

/// Holds values read for connections about to start; [`release`] lets them go.
pub(crate) fn hold(values: Vec<(String, Secret)>) {
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    held.get_or_insert_with(HashMap::new).extend(values);
}

/// Lets go of every held value, once the connection has started.
pub(crate) fn release() {
    *HELD.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The password connecting to `node` uses: the one read from its manager while the
/// connection starts, otherwise the file's.
pub(crate) fn password(doc: &Document, node: NodeId) -> String {
    let cons = doc.cons();
    if let Some(id) = cons.get(node).map(|n| n.id()) {
        let held = HELD.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(value) = held.as_ref().and_then(|h| h.get(id)) {
            return value.to_string();
        }
    }
    doc.decrypt_secret(cons.encrypted_password(node)).unwrap_or_default()
}

/// KeePassXC's address for a connection: `<scheme>://<host>[:<port>]`, the scheme from its
/// protocol, the port when it is not the protocol's own. KeePassXC matches it against the
/// URLs its entries are saved with.
pub(crate) fn address_of(cons: &ConfCons, node: NodeId) -> String {
    let protocol = cons.protocol_type(node);
    let scheme = match protocol {
        "SSH1" | "SSH2" => "ssh",
        "RDP" => "rdp",
        "VNC" => "vnc",
        "Telnet" => "telnet",
        "Rlogin" => "rlogin",
        "HTTP" => "http",
        "HTTPS" => "https",
        other => return format!("{}://{}", other.to_ascii_lowercase(), host_only(cons.hostname(node))),
    };
    let host = host_only(cons.hostname(node));
    let port = cons.port(node);
    if port > 0 && port != ony_core::model::default_port(protocol) {
        format!("{scheme}://{host}:{port}")
    } else {
        format!("{scheme}://{host}")
    }
}

/// A host as typed, without a `user@` in front: KeePassXC is asked about the machine.
fn host_only(host: &str) -> String {
    let host = host.trim();
    host.rsplit_once('@').map_or(host, |(_, h)| h).to_owned()
}

// --- Before a connection starts ------------------------------------------------------------------

use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::WindowExt;
use gpui_kit::*;

use crate::dialogs::{self, Choice, Style};
use crate::workspace::{Source, Workspace};

/// What runs once the passwords are read.
pub(crate) type Then = Rc<dyn Fn(&mut Workspace, &mut Window, &mut Context<Workspace>)>;

/// How long reading may take before the "Reading…" dialog shows: KeePassXC unlocked answers
/// in a moment, and a dialog that flashes is worse than none.
const QUIET: Duration = Duration::from_millis(400);

impl Workspace {
    /// Runs `job` on a thread of its own, saying `title` (`body`) in a dialog with a Stop
    /// button if it takes more than a moment, and gives what it returned to `done`: `None`
    /// when the person stopped it.
    pub(crate) fn wait_for<R: Send + 'static>(
        &mut self,
        title: String,
        body: String,
        job: impl FnOnce(keepassxc::Cancelled) -> R + Send + 'static,
        done: impl FnOnce(&mut Workspace, Option<R>, &mut Window, &mut Context<Workspace>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cancelled = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));
        let shown = Arc::new(AtomicBool::new(false));
        let (tx, rx) = futures::channel::oneshot::channel();
        {
            let cancelled = cancelled.clone();
            std::thread::spawn(move || {
                let stop = || cancelled.load(Ordering::Relaxed);
                let _ = tx.send(job(&stop));
            });
        }
        // The dialog, unless it is over by then.
        {
            let (cancelled, finished, shown) = (cancelled.clone(), finished.clone(), shown.clone());
            cx.spawn_in(window, async move |_, cx| {
                cx.background_executor().timer(QUIET).await;
                let _ = cx.update(|window, cx| {
                    if finished.load(Ordering::Relaxed) {
                        return;
                    }
                    shown.store(true, Ordering::Relaxed);
                    let stop = cancelled.clone();
                    let choice =
                        Choice::new(t("Ony.Vault.Stop"), Style::Plain, move |_, _| stop.store(true, Ordering::Relaxed));
                    dialogs::ask(window, cx, title, body, vec![choice.on_escape()]);
                });
            })
            .detach();
        }
        cx.spawn_in(window, async move |this, cx| {
            let result = rx.await.ok();
            finished.store(true, Ordering::Relaxed);
            let _ = this.update_in(cx, |w, window, cx| {
                let stopped = cancelled.load(Ordering::Relaxed);
                if shown.load(Ordering::Relaxed) && !stopped {
                    window.close_dialog(cx);
                }
                done(w, result.filter(|_| !stopped), window, cx);
            });
        })
        .detach();
    }

    /// Runs `then` once the passwords connecting to `source` takes from password managers are
    /// read and held; at once when it takes none. If reading fails, the person can try again,
    /// connect without them (the connection then asks, as it does without a password), or not
    /// connect.
    pub(crate) fn with_vault(&mut self, source: Source, then: Then, window: &mut Window, cx: &mut Context<Self>) {
        let Some((doc, node)) = self.document_of(source) else { return then(self, window, cx) };
        let wanted = match needed(doc, node) {
            Ok(w) if w.is_empty() => return then(self, window, cx),
            Ok(w) => w,
            Err(e) => return self.vault_failed(source, e, then, window, cx),
        };
        let name = wanted[0].provider().name();
        self.wait_for(
            tf("Ony.Vault.ReadingTitle", &[name]),
            tf("Ony.Vault.ReadingBody", &[name]),
            move |stop| fetch(&wanted, &keepassxc::default_endpoint(), stop),
            move |w, result, window, cx| match result {
                None => {}
                Some(Ok(values)) => {
                    hold(values);
                    then(w, window, cx);
                    release();
                }
                Some(Err(e)) => w.vault_failed(source, e, then, window, cx),
            },
            window,
            cx,
        );
    }

    fn vault_failed(
        &mut self,
        source: Source,
        error: VaultError,
        then: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity().downgrade();
        let (again, without) = (then.clone(), then);
        let (that, this2) = (this.clone(), this);
        let choices = vec![
            Choice::new(t("Ony.Vault.Retry"), Style::Primary, move |window, cx| {
                let again = again.clone();
                let _ = that.update(cx, |w, cx| w.with_vault(source, again, window, cx));
            }),
            Choice::new(t("Ony.Vault.WithoutIt"), Style::Plain, move |window, cx| {
                let without = without.clone();
                let _ = this2.update(cx, |w, cx| without(w, window, cx));
            }),
            Choice::cancel(t("Ony.Vault.Cancel")),
        ];
        dialogs::ask(window, cx, tf("Ony.Vault.FailedTitle", &[error.provider().name()]), error.message(), choices);
    }

    /// File › Password Managers: whether the file is connected to KeePassXC, and connecting or
    /// forgetting it.
    pub(crate) fn ask_password_managers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.doc() else { return };
        let this = cx.entity().downgrade();
        let (title, body, choices) = match association(doc) {
            Some(a) => {
                let (check, forget) = (this.clone(), this);
                (
                    t("Ony.Vault.Managers.Title").to_owned(),
                    tf("Ony.Vault.KeePassXC.Connected", &[&a.id]),
                    vec![
                        Choice::new(t("Ony.Vault.KeePassXC.Check"), Style::Primary, move |window, cx| {
                            let _ = check.update(cx, |w, cx| w.check_keepassxc(window, cx));
                        }),
                        Choice::new(t("Ony.Vault.KeePassXC.Forget"), Style::Danger, move |_, cx| {
                            let _ = forget.update(cx, |w, cx| w.keep_keepassxc(None, cx));
                        }),
                        Choice::cancel(t("Ony.Vault.Close")),
                    ],
                )
            }
            None => (
                t("Ony.Vault.Managers.Title").to_owned(),
                t("Ony.Vault.KeePassXC.NotConnectedYet").to_owned(),
                vec![
                    Choice::new(t("Ony.Vault.KeePassXC.Connect"), Style::Primary, move |window, cx| {
                        let _ = this.update(cx, |w, cx| w.connect_keepassxc(window, cx));
                    }),
                    Choice::cancel(t("Ony.Vault.Close")),
                ],
            ),
        };
        dialogs::ask(window, cx, title, body, choices);
    }

    /// Asks KeePassXC to let Ony in, and keeps the association in the file.
    pub(crate) fn connect_keepassxc(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.wait_for(
            t("Ony.Vault.KeePassXC.Connecting").to_owned(),
            t("Ony.Vault.KeePassXC.ConnectingBody").to_owned(),
            |stop| {
                let channel = keepassxc::connect(&keepassxc::default_endpoint(), stop)?;
                keepassxc::Session::open(channel, stop)?.associate(stop)
            },
            |w, result, window, cx| match result {
                None => {}
                Some(Ok(a)) => {
                    w.keep_keepassxc(Some(&a), cx);
                    let body = tf("Ony.Vault.KeePassXC.Connected", &[&a.id]);
                    dialogs::ask(
                        window,
                        cx,
                        t("Ony.Vault.Managers.Title"),
                        body,
                        vec![Choice::cancel(t("Ony.Vault.Close"))],
                    );
                }
                Some(Err(e)) => {
                    let body = keepassxc_message(&e, "");
                    let title = tf("Ony.Vault.KeePassXC.ConnectFailed", &[Provider::KeePassXc.name()]);
                    dialogs::ask(window, cx, title, body, vec![Choice::cancel(t("Ony.Vault.Close"))]);
                }
            },
            window,
            cx,
        );
    }

    /// Asks KeePassXC whether it still knows the file.
    fn check_keepassxc(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(a) = self.doc().and_then(association) else { return };
        self.wait_for(
            t("Ony.Vault.KeePassXC.Checking").to_owned(),
            tf("Ony.Vault.ReadingBody", &[Provider::KeePassXc.name()]),
            move |stop| {
                let channel = keepassxc::connect(&keepassxc::default_endpoint(), stop)?;
                keepassxc::Session::open(channel, stop)?.test_associate(&a, stop)
            },
            |_, result, window, cx| {
                let body = match result {
                    None => return,
                    Some(Ok(())) => t("Ony.Vault.KeePassXC.Works").to_owned(),
                    Some(Err(e)) => keepassxc_message(&e, ""),
                };
                dialogs::ask(
                    window,
                    cx,
                    t("Ony.Vault.Managers.Title"),
                    body,
                    vec![Choice::cancel(t("Ony.Vault.Close"))],
                );
            },
            window,
            cx,
        );
    }

    /// Lists the logins KeePassXC has for `node`'s address, and makes the one picked the
    /// connection's entry. A connection without a user name takes the entry's.
    pub(crate) fn choose_keepassxc_entry(&mut self, node: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.doc() else { return };
        let Some(a) = association(doc) else { return self.ask_password_managers(window, cx) };
        let address = address_of(doc.cons(), node);
        let asked = address.clone();
        self.wait_for(
            t("Ony.Vault.KeePassXC.Checking").to_owned(),
            tf("Ony.Vault.ReadingBody", &[Provider::KeePassXc.name()]),
            move |stop| {
                let channel = keepassxc::connect(&keepassxc::default_endpoint(), stop)?;
                keepassxc::Session::open(channel, stop)?.logins(&asked, &a, true, stop)
            },
            move |w, result, window, cx| {
                let logins = match result {
                    None => return,
                    Some(Ok(l)) if l.is_empty() => {
                        let body = tf("Ony.Vault.KeePassXC.NoLogins", &[&address]);
                        let title = t("Ony.Vault.KeePassXC.ChooseTitle");
                        return dialogs::ask(window, cx, title, body, vec![Choice::cancel(t("Ony.Vault.Close"))]);
                    }
                    Some(Ok(l)) => l,
                    Some(Err(e)) => {
                        let title = tf("Ony.Vault.FailedTitle", &[Provider::KeePassXc.name()]);
                        let body = keepassxc_message(&e, &address);
                        return dialogs::ask(window, cx, title, body, vec![Choice::cancel(t("Ony.Vault.Close"))]);
                    }
                };
                // Only what the list shows and the choice needs: the passwords go now.
                let entries: Vec<(String, String)> = logins.iter().map(|l| (l.uuid.clone(), l.login.clone())).collect();
                let labels = logins
                    .iter()
                    .map(|l| {
                        let name = if l.name.is_empty() { t("Ony.Vault.KeePassXC.Untitled") } else { &l.name };
                        if l.login.is_empty() { name.to_owned() } else { format!("{name} — {}", l.login) }.into()
                    })
                    .collect();
                drop(logins);
                let this = cx.entity().downgrade();
                dialogs::pick(
                    window,
                    cx,
                    t("Ony.Vault.KeePassXC.ChooseTitle"),
                    tf("Ony.Vault.KeePassXC.ChooseBody", &[&address]),
                    labels,
                    t("Ony.Vault.Cancel"),
                    move |i, _, cx| {
                        let Some((uuid, login)) = entries.get(i).cloned() else { return };
                        let reference = Reference::KeePassXc { uuid, address: address.clone() }.to_string();
                        let _ = this.update(cx, |w, cx| {
                            w.change(
                                |cons| {
                                    let empty_user = cons.username(node).is_empty();
                                    if let Some(n) = cons.get_mut(node) {
                                        n.set_attr(
                                            ony_vault::PROVIDER_ATTRIBUTE,
                                            Provider::KeePassXc.attribute_value(),
                                        );
                                        n.set_attr("InheritExternalCredentialProvider", "false");
                                        n.set_attr(ony_vault::REFERENCE_ATTRIBUTE, reference);
                                        n.set_attr("InheritUserViaAPI", "false");
                                        if empty_user && !login.is_empty() {
                                            n.set_attr("Username", login);
                                            n.set_attr("InheritUsername", "false");
                                        }
                                    }
                                },
                                cx,
                            )
                        });
                    },
                );
                let _ = w;
            },
            window,
            cx,
        );
    }

    /// Keeps `association` in the file, or forgets the one it has, and saves.
    fn keep_keepassxc(&mut self, association: Option<&Association>, cx: &mut Context<Self>) {
        let details = association.map(association_details);
        let kept = self.change_document(|doc| {
            doc.set_password_manager(Provider::KeePassXc.attribute_value(), details.as_deref().map(String::as_str))
        });
        if kept {
            self.save_now(cx);
        }
        cx.notify();
    }
}
