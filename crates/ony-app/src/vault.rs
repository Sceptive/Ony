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
use ony_vault::entries::{self, Entry};
use ony_vault::keepass::{self, Details};
use ony_vault::{bitwarden, onepassword, passbolt, protonpass};
use ony_vault::{Provider, Reference, Secret};

use crate::strings::{t, tf};

/// What was read for connections being started, by the machine's `Id`: the entry's password
/// and user name. Empty between starts.
static HELD: Mutex<Option<HashMap<String, Login>>> = Mutex::new(None);

/// An entry's password and user name.
pub(crate) type Login = (Secret, String);

/// The manager and the reference a connection names, inheritance followed; `None` when it
/// names none, or one Ony does not know (its password is then the file's).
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
    BadReference { machine: String, provider: Provider, text: String },
    /// The file has no database for the manager yet (File › Password Managers).
    NotConnected { provider: Provider },
    /// The database did not open, or has no such entry.
    KeePass { machine: String, error: keepass::Error },
    /// 1Password did not answer, or has no such item.
    OnePassword { machine: String, error: onepassword::Error },
    /// The Bitwarden vault did not open, or has no such item.
    Bitwarden { machine: String, error: bitwarden::Error },
    /// The Passbolt vault did not open, or has no such resource.
    Passbolt { machine: String, error: passbolt::Error },
    /// pass-cli did not answer, or Proton Pass has no such item.
    ProtonPass { machine: String, error: protonpass::Error },
}

impl VaultError {
    pub(crate) fn provider(&self) -> Provider {
        match self {
            VaultError::BadReference { provider, .. } | VaultError::NotConnected { provider } => *provider,
            VaultError::KeePass { .. } => Provider::KeePassXc,
            VaultError::OnePassword { .. } => Provider::OnePassword,
            VaultError::Bitwarden { .. } => Provider::Bitwarden,
            VaultError::Passbolt { .. } => Provider::Passbolt,
            VaultError::ProtonPass { .. } => Provider::ProtonPass,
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
            VaultError::NotConnected { .. } => t("Ony.Vault.NotConnected").to_owned(),
            VaultError::KeePass { machine, error } => keepass_message(error, machine),
            VaultError::OnePassword { machine, error } => onepassword_message(error, machine),
            VaultError::Bitwarden { machine, error } => crate::vault_bitwarden::message(error, machine),
            VaultError::Passbolt { machine, error } => crate::vault_passbolt::message(error, machine),
            VaultError::ProtonPass { machine, error } => crate::vault_protonpass::message(error, machine),
        }
    }
}

/// What a KeePass error means to the person.
pub(crate) fn keepass_message(error: &keepass::Error, machine: &str) -> String {
    use keepass::Error as E;
    match error {
        E::Missing(path) => tf("Ony.Vault.KeePass.Missing", &[path]),
        E::Unreadable(path, why) => tf("Ony.Vault.KeePass.Unreadable", &[path, why]),
        E::WrongKey => t("Ony.Vault.KeePass.WrongKey").to_owned(),
        E::KeyFile(path, why) => tf("Ony.Vault.KeePass.KeyFileFailed", &[path, why]),
        E::Format(path, why) => tf("Ony.Vault.KeePass.Format", &[path, why]),
        E::NoEntry(_) => tf("Ony.Vault.KeePass.NoEntry", &[machine]),
    }
}

/// What a 1Password error means to the person.
pub(crate) fn onepassword_message(error: &onepassword::Error, machine: &str) -> String {
    use onepassword::Error as E;
    match error {
        E::NotInstalled => t("Ony.Vault.OnePassword.NotInstalled").to_owned(),
        E::NotIntegrated(said) => tf("Ony.Vault.OnePassword.NotIntegrated", &[said]),
        E::Declined => t("Ony.Vault.OnePassword.Declined").to_owned(),
        E::TimedOut => t("Ony.Vault.OnePassword.TimedOut").to_owned(),
        E::NotFound(said) => tf("Ony.Vault.OnePassword.NotFound", &[machine, said]),
        E::Ambiguous(said) => tf("Ony.Vault.OnePassword.Ambiguous", &[machine, said]),
        E::NoPassword => tf("Ony.Vault.OnePassword.NoPassword", &[machine]),
        E::Cancelled => t("Ony.Vault.OnePassword.Stopped").to_owned(),
        E::Failed(said) => tf("Ony.Vault.OnePassword.Failed", &[said]),
    }
}

/// One password to read: for the machine with `id`, called `machine`, from `reference`.
#[derive(Clone, Debug)]
pub(crate) struct Wanted {
    id: String,
    machine: String,
    reference: Reference,
}

/// What connecting needs read: the KeePass database and the Bitwarden and Passbolt accounts,
/// when one of its machines reads from them, and the machines.
pub(crate) struct Needed {
    keepass: Option<Details>,
    bitwarden: Option<bitwarden::Details>,
    passbolt: Option<passbolt::Details>,
    wanted: Vec<Wanted>,
}

use ony_core::secrets::{BITWARDEN_ATTRIBUTE, KEEPASS_ATTRIBUTE, PASSBOLT_ATTRIBUTE};

/// The sealed attribute that keeps how to open `provider`'s vault, for the managers Ony opens
/// itself.
pub(crate) fn kept_in(provider: Provider) -> Option<&'static str> {
    match provider {
        Provider::KeePassXc => Some(KEEPASS_ATTRIBUTE),
        Provider::Bitwarden => Some(BITWARDEN_ATTRIBUTE),
        Provider::Passbolt => Some(PASSBOLT_ATTRIBUTE),
        _ => None,
    }
}

/// What `node` opens its vault with, kept in `attribute`: sealed on the node or the nearest
/// folder above it that has one.
pub(crate) fn kept_of<T>(doc: &Document, node: NodeId, attribute: &str, read: fn(&str) -> Option<T>) -> Option<T> {
    let cons = doc.cons();
    let mut at = Some(node);
    while let Some(n) = at {
        if let Some(sealed) = cons.get(n).and_then(|x| x.attr(attribute)).filter(|v| !v.is_empty()) {
            return read(&doc.decrypt_secret(sealed)?);
        }
        at = cons.parent(n);
    }
    None
}

/// What the file opens a vault with, if it has it: the first that reads among those its
/// nodes keep in `attribute`, in tree order. The file keeps it on the connections that read
/// from the vault (or on its first node until one does), so that every Ony release keeps it:
/// older ones keep an attribute they do not know, and a header setting they did not, before
/// 0.1.1-beta.
pub(crate) fn kept<T>(doc: &Document, attribute: &str, read: fn(&str) -> Option<T>) -> Option<T> {
    let cons = doc.cons();
    cons.all_nodes().into_iter().find_map(|n| {
        let sealed = cons.get(n)?.attr(attribute).filter(|v| !v.is_empty())?;
        read(&doc.decrypt_secret(sealed)?)
    })
}

/// The KeePass database `node` reads from.
fn details_of(doc: &Document, node: NodeId) -> Option<Details> {
    kept_of(doc, node, KEEPASS_ATTRIBUTE, Details::from_text)
}

/// The KeePass database the file reads from, if it has one.
pub(crate) fn details(doc: &Document) -> Option<Details> {
    kept(doc, KEEPASS_ATTRIBUTE, Details::from_text)
}

/// Where the file keeps what opens `provider`'s vault: the nodes that keep it already or read
/// from that manager themselves; the first top-level node when none does.
fn keepers(cons: &ConfCons, provider: Provider) -> Vec<NodeId> {
    let Some(attribute) = kept_in(provider) else { return Vec::new() };
    let reading: Vec<NodeId> = cons
        .all_nodes()
        .into_iter()
        .filter(|n| {
            cons.get(*n).is_some_and(|x| {
                x.attr(attribute).is_some_and(|v| !v.is_empty())
                    || x.attr(ony_vault::PROVIDER_ATTRIBUTE)
                        .is_some_and(|p| p.eq_ignore_ascii_case(provider.attribute_value()))
            })
        })
        .collect();
    if reading.is_empty() {
        cons.roots().iter().copied().take(1).collect()
    } else {
        reading
    }
}

/// The passwords connecting to `node` needs from managers, its own and its jump hosts', and
/// the database to read them from. Machines whose manager Ony does not read from yet are left
/// out (the file's password, or the person, answers for them, as before).
pub(crate) fn needed(doc: &Document, node: NodeId) -> Result<Option<Needed>, VaultError> {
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
        let bad = || VaultError::BadReference { machine: machine.clone(), provider, text: text.clone() };
        let reference = Reference::parse(provider, &text).map_err(|_| bad())?;
        out.push(Wanted { id: x.id().to_owned(), machine, reference });
    }
    if out.is_empty() {
        return Ok(None);
    }
    let reads = |p: Provider| out.iter().any(|w| w.reference.provider() == p);
    let keepass = if reads(Provider::KeePassXc) {
        Some(
            details_of(doc, node)
                .or_else(|| details(doc))
                .ok_or(VaultError::NotConnected { provider: Provider::KeePassXc })?,
        )
    } else {
        None
    };
    let bitwarden = if reads(Provider::Bitwarden) {
        Some(
            kept_of(doc, node, BITWARDEN_ATTRIBUTE, bitwarden::Details::from_text)
                .or_else(|| kept(doc, BITWARDEN_ATTRIBUTE, bitwarden::Details::from_text))
                .ok_or(VaultError::NotConnected { provider: Provider::Bitwarden })?,
        )
    } else {
        None
    };
    let passbolt = if reads(Provider::Passbolt) {
        Some(
            kept_of(doc, node, PASSBOLT_ATTRIBUTE, passbolt::Details::from_text)
                .or_else(|| kept(doc, PASSBOLT_ATTRIBUTE, passbolt::Details::from_text))
                .ok_or(VaultError::NotConnected { provider: Provider::Passbolt })?,
        )
    } else {
        None
    };
    Ok(Some(Needed { keepass, bitwarden, passbolt, wanted: out }))
}

impl Needed {
    /// The name the "Reading…" dialog gives what is read, and what it tells the person.
    fn shown(&self) -> (String, String) {
        if let Some(d) = &self.keepass {
            (d.database_name(), t("Ony.Vault.ReadingBody").to_owned())
        } else if let Some(d) = &self.bitwarden {
            (d.server_name(), t("Ony.Vault.ReadingBody").to_owned())
        } else if let Some(d) = &self.passbolt {
            (d.server_name(), t("Ony.Vault.ReadingBody").to_owned())
        } else if self.wanted.iter().all(|w| w.reference.provider() == Provider::ProtonPass) {
            (Provider::ProtonPass.name().to_owned(), t("Ony.Vault.ProtonPass.CheckingBody").to_owned())
        } else {
            (Provider::OnePassword.name().to_owned(), t("Ony.Vault.OnePassword.ReadingBody").to_owned())
        }
    }
}

/// Reads them, the KeePass database opened once. Blocking: opening a database is slow by
/// design, and 1Password waits for the person to allow Ony. `cancelled` stops op.
pub(crate) fn fetch(needed: &Needed, cancelled: &dyn Fn() -> bool) -> Result<Vec<(String, Login)>, VaultError> {
    let (details, wanted) = (needed.keepass.as_ref(), &needed.wanted);
    let mut db = None;
    let mut vault: Option<bitwarden::Opened> = None;
    let mut passbolt_vault: Option<passbolt::Opened> = None;
    let mut out = Vec::new();
    for w in wanted {
        let login = match &w.reference {
            Reference::KeePass { uuid, .. } => {
                let failed = |error| VaultError::KeePass { machine: w.machine.clone(), error };
                if db.is_none() {
                    let d = details.ok_or(VaultError::NotConnected { provider: Provider::KeePassXc })?;
                    db = Some(keepass::open(d).map_err(failed)?);
                }
                db.as_ref()
                    .map(|db| db.login(uuid))
                    .unwrap_or(Err(keepass::Error::NoEntry(uuid.clone())))
                    .map_err(failed)?
            }
            Reference::OnePassword(item) => onepassword::login(item, cancelled)
                .map_err(|error| VaultError::OnePassword { machine: w.machine.clone(), error })?,
            Reference::ProtonPass(item) => protonpass::login(item, cancelled)
                .map_err(|error| VaultError::ProtonPass { machine: w.machine.clone(), error })?,
            Reference::Bitwarden { id, .. } => {
                let failed = |error| VaultError::Bitwarden { machine: w.machine.clone(), error };
                if vault.is_none() {
                    let d =
                        needed.bitwarden.as_ref().ok_or(VaultError::NotConnected { provider: Provider::Bitwarden })?;
                    vault = Some(bitwarden::open(d, &crate::vault_bitwarden::device(), cancelled).map_err(failed)?);
                }
                vault
                    .as_ref()
                    .map(|v| v.login(id))
                    .unwrap_or(Err(bitwarden::Error::NoEntry(id.clone())))
                    .map_err(failed)?
            }
            Reference::Passbolt { id, .. } => {
                let failed = |error| VaultError::Passbolt { machine: w.machine.clone(), error };
                if passbolt_vault.is_none() {
                    let d =
                        needed.passbolt.as_ref().ok_or(VaultError::NotConnected { provider: Provider::Passbolt })?;
                    passbolt_vault = Some(passbolt::open(d, cancelled).map_err(failed)?);
                }
                passbolt_vault
                    .as_ref()
                    .map(|v| v.login(id))
                    .unwrap_or(Err(passbolt::Error::NoEntry(id.clone())))
                    .map_err(failed)?
            }
        };
        out.push((w.id.clone(), login));
    }
    Ok(out)
}

/// Holds values read for connections about to start; [`release`] lets them go.
pub(crate) fn hold(values: Vec<(String, Login)>) {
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
        if let Some((password, _)) = held.as_ref().and_then(|h| h.get(id)) {
            return password.to_string();
        }
    }
    doc.decrypt_secret(cons.encrypted_password(node)).unwrap_or_default()
}

/// The user name connecting to `node` uses: the connection's own (or its folder's) when it has
/// one, otherwise that of its KeePass entry while the connection starts.
pub(crate) fn username(doc: &Document, node: NodeId) -> String {
    let cons = doc.cons();
    let own = cons.username(node);
    if !own.trim().is_empty() {
        return own.to_owned();
    }
    let Some(id) = cons.get(node).map(|n| n.id()) else { return String::new() };
    let held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    held.as_ref().and_then(|h| h.get(id)).map(|(_, user)| user.clone()).unwrap_or_default()
}

// --- Before a connection starts ------------------------------------------------------------------

use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::dialogs::{self, Choice, Style};
use crate::workspace::{Source, Workspace};

/// What runs once the passwords are read.
pub(crate) type Then = Rc<dyn Fn(&mut Workspace, &mut Window, &mut Context<Workspace>)>;

/// How long reading may take before the "Reading…" dialog shows: a dialog that flashes is
/// worse than none.
const QUIET: Duration = Duration::from_millis(400);

impl Workspace {
    /// Runs `job` on a thread of its own, saying `title` (`body`) in a dialog with a Stop
    /// button if it takes more than a moment, and gives what it returned to `done`: `None`
    /// when the person stopped it. The job is told through the function it is given, and its
    /// result is dropped.
    pub(crate) fn wait_for<R: Send + 'static>(
        &mut self,
        title: String,
        body: String,
        job: impl FnOnce(&dyn Fn() -> bool) -> R + Send + 'static,
        done: impl FnOnce(&mut Workspace, Option<R>, &mut Window, &mut Context<Workspace>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let stopped = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));
        let shown = Arc::new(AtomicBool::new(false));
        let (tx, rx) = futures::channel::oneshot::channel();
        {
            let stopped = stopped.clone();
            std::thread::spawn(move || {
                let _ = tx.send(job(&|| stopped.load(Ordering::Relaxed)));
            });
        }
        // The dialog, unless it is over by then.
        {
            let (stopped, finished, shown) = (stopped.clone(), finished.clone(), shown.clone());
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(QUIET).await;
                let _ = cx.update(|window, cx| {
                    if finished.load(Ordering::Relaxed) {
                        return;
                    }
                    shown.store(true, Ordering::Relaxed);
                    let (stop, this) = (stopped.clone(), this.clone());
                    let choice = Choice::new(t("Ony.Vault.Stop"), Style::Plain, move |_, cx| {
                        stop.store(true, Ordering::Relaxed);
                        let _ = this.update(cx, |_, cx| cx.notify());
                    });
                    dialogs::ask(window, cx, title, body, vec![choice.on_escape()]);
                });
            })
            .detach();
        }
        cx.spawn_in(window, async move |this, cx| {
            let result = rx.await.ok();
            finished.store(true, Ordering::Relaxed);
            let _ = this.update_in(cx, |w, window, cx| {
                let stopped = stopped.load(Ordering::Relaxed);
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
        let needed = match needed(doc, node) {
            Ok(None) => return then(self, window, cx),
            Ok(Some(n)) => n,
            Err(e) => return self.vault_failed(source, e, then, window, cx),
        };
        let (name, body) = needed.shown();
        self.wait_for(
            tf("Ony.Vault.ReadingTitle", &[&name]),
            body,
            move |stop| fetch(&needed, stop),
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

    /// File › Password Managers: which manager to set up, of those Ony opens itself.
    pub(crate) fn ask_password_managers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ws = cx.entity().downgrade();
        let keepass = {
            let ws = ws.clone();
            Choice::new(t("Ony.Vault.Managers.KeePass"), Style::Plain, move |window, cx| {
                let _ = ws.update(cx, |w, cx| w.ask_keepass(window, cx));
            })
        };
        let bitwarden = {
            let ws = ws.clone();
            Choice::new(t("Ony.Vault.Managers.Bitwarden"), Style::Plain, move |window, cx| {
                let _ = ws.update(cx, |w, cx| w.ask_bitwarden(window, cx));
            })
        };
        let passbolt = {
            let ws = ws.clone();
            Choice::new(t("Ony.Vault.Managers.Passbolt"), Style::Plain, move |window, cx| {
                let _ = ws.update(cx, |w, cx| w.ask_passbolt(window, cx));
            })
        };
        let protonpass = Choice::new(t("Ony.Vault.Managers.ProtonPass"), Style::Plain, move |window, cx| {
            let _ = ws.update(cx, |w, cx| w.ask_protonpass(window, cx));
        });
        dialogs::ask(
            window,
            cx,
            t("Ony.Vault.Managers.Title"),
            t("Ony.Vault.Managers.Which"),
            vec![keepass, bitwarden, passbolt, protonpass, Choice::cancel(t("Ony.Vault.Cancel"))],
        );
    }

    /// The KeePass database the file reads from, its key, and forgetting it.
    pub(crate) fn ask_keepass(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<KeePassForm>> {
        let doc = self.doc()?;
        let current = details(doc);
        let ws = cx.entity().downgrade();
        let form = cx.new(|cx| KeePassForm::new(ws, current, window, cx));
        let focus = form.read(cx).database.clone();
        let shown = form.clone();
        window.open_dialog(cx, move |dialog, _, _| {
            dialog.w(px(560.)).close_button(false).overlay_closable(false).child(shown.clone())
        });
        focus.update(cx, |s, cx| s.focus(window, cx));
        Some(form)
    }

    /// Keeps `details` in the file, sealed, on every node that keeps a database or reads from
    /// KeePass; or, with `None`, forgets the database everywhere. Then saves.
    pub(crate) fn keep_keepass(&mut self, details: Option<&Details>, cx: &mut Context<Self>) {
        self.keep_sealed(Provider::KeePassXc, details.map(|d| d.to_text()), cx);
    }

    /// Keeps `plain` sealed, for `provider`, on the nodes that keep it or read from that
    /// manager; or, with `None`, forgets it everywhere. Then saves.
    pub(crate) fn keep_sealed(
        &mut self,
        provider: Provider,
        plain: Option<zeroize::Zeroizing<String>>,
        cx: &mut Context<Self>,
    ) {
        let Some(attribute) = kept_in(provider) else { return };
        let kept = self.change_document(|doc| -> Result<(), ony_core::SaveError> {
            let sealed = match &plain {
                Some(p) => Some(doc.encrypt_secret(p)?),
                None => None,
            };
            let cons = doc.cons_mut().map_err(ony_core::SaveError::ReadOnly)?;
            let targets = match &sealed {
                Some(_) => keepers(cons, provider),
                None => cons.all_nodes(),
            };
            for n in targets {
                let Some(x) = cons.get_mut(n) else { continue };
                match &sealed {
                    Some(v) => x.set_attr(attribute, v.clone()),
                    None => {
                        x.attributes.remove(attribute);
                    }
                }
            }
            Ok(())
        });
        if kept {
            self.save_now(cx);
        }
        cx.notify();
    }

    /// Opens the file's database and lists its entries, those that fit `node` first; the one
    /// picked becomes the connection's entry.
    pub(crate) fn choose_keepass_entry(&mut self, node: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.doc() else { return };
        let Some(details) = details(doc) else {
            self.ask_keepass(window, cx);
            return;
        };
        let cons = doc.cons();
        let (name, host) =
            (cons.get(node).map(|n| n.name().to_owned()).unwrap_or_default(), cons.hostname(node).to_owned());
        let database = details.database_name();
        self.wait_for(
            tf("Ony.Vault.KeePass.OpeningTitle", &[&database]),
            t("Ony.Vault.ReadingBody").to_owned(),
            move |_| keepass::open(&details).map(|db| db.entries()),
            move |w, result, window, cx| {
                let entries = match result {
                    None => return,
                    Some(Ok(e)) => e,
                    Some(Err(e)) => {
                        let title = tf("Ony.Vault.FailedTitle", &[Provider::KeePassXc.name()]);
                        let body = keepass_message(&e, &name);
                        return dialogs::ask(window, cx, title, body, vec![Choice::cancel(t("Ony.Vault.Close"))]);
                    }
                };
                let ws = cx.entity().downgrade();
                let picker =
                    cx.new(|cx| EntryPicker::new(ws, Provider::KeePassXc, node, (&name, &host), entries, window, cx));
                w.show_picker(picker, window, cx);
            },
            window,
            cx,
        );
    }

    pub(crate) fn show_picker(&mut self, picker: Entity<EntryPicker>, window: &mut Window, cx: &mut Context<Self>) {
        let focus = picker.read(cx).search.clone();
        window.open_dialog(cx, move |dialog, _, _| {
            dialog.w(px(620.)).close_button(false).overlay_closable(false).child(picker.clone())
        });
        focus.update(cx, |s, cx| s.focus(window, cx));
    }

    /// Credentials › Entry › Choose: the entries of the manager `node` reads from.
    pub(crate) fn choose_entry(&mut self, node: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.doc() else { return };
        match reference(doc.cons(), node).map(|(p, _)| p) {
            Some(Provider::KeePassXc) => self.choose_keepass_entry(node, window, cx),
            Some(Provider::OnePassword) => self.choose_onepassword_item(node, window, cx),
            Some(Provider::ProtonPass) => self.choose_protonpass_item(node, window, cx),
            Some(Provider::Bitwarden) => self.choose_bitwarden_item(node, window, cx),
            Some(Provider::Passbolt) => self.choose_passbolt_resource(node, window, cx),
            _ => {}
        }
    }

    /// Lists the items of every 1Password account op knows, those that fit `node` first; the
    /// one picked becomes the connection's item.
    pub(crate) fn choose_onepassword_item(&mut self, node: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.doc() else { return };
        let cons = doc.cons();
        let (name, host) =
            (cons.get(node).map(|n| n.name().to_owned()).unwrap_or_default(), cons.hostname(node).to_owned());
        self.wait_for(
            t("Ony.Vault.OnePassword.Listing").to_owned(),
            t("Ony.Vault.OnePassword.ReadingBody").to_owned(),
            |stop| -> Result<Vec<Entry>, onepassword::Error> {
                let accounts = onepassword::accounts(stop)?;
                let several = accounts.len() > 1;
                let mut items = Vec::new();
                for a in &accounts {
                    items.extend(onepassword::items(a, several, stop)?);
                }
                Ok(items)
            },
            move |w, result, window, cx| {
                let close = || vec![Choice::cancel(t("Ony.Vault.Close"))];
                let title = tf("Ony.Vault.FailedTitle", &[Provider::OnePassword.name()]);
                let items = match result {
                    None => return,
                    Some(Ok(i)) if i.is_empty() => {
                        return dialogs::ask(window, cx, title, t("Ony.Vault.OnePassword.NoItems"), close());
                    }
                    Some(Ok(i)) => i,
                    Some(Err(e)) => return dialogs::ask(window, cx, title, onepassword_message(&e, &name), close()),
                };
                let ws = cx.entity().downgrade();
                let picker =
                    cx.new(|cx| EntryPicker::new(ws, Provider::OnePassword, node, (&name, &host), items, window, cx));
                w.show_picker(picker, window, cx);
            },
            window,
            cx,
        );
    }

    /// Quick Connect's Password from: lists `provider`'s entries, from the file's account for
    /// the managers Ony opens itself, those that fit `(name, host)` first; the one picked goes
    /// back to the questions.
    pub(crate) fn choose_for_quick(
        &mut self,
        provider: Provider,
        (name, host): (String, String),
        quick: WeakEntity<crate::quick_dialog::QuickDialog>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        type Job = Box<dyn FnOnce(&dyn Fn() -> bool) -> Result<Vec<Entry>, VaultError> + Send>;
        let doc = self.doc.as_ref();
        let not_connected = VaultError::NotConnected { provider };
        let machine = name.clone();
        let job: Result<Job, VaultError> = match provider {
            Provider::KeePassXc => doc.and_then(details).ok_or(not_connected).map(|d| -> Job {
                Box::new(move |_| {
                    keepass::open(&d).map(|db| db.entries()).map_err(|error| VaultError::KeePass { machine, error })
                })
            }),
            Provider::Bitwarden => doc.and_then(crate::vault_bitwarden::account).ok_or(not_connected).map(|d| -> Job {
                Box::new(move |stop| {
                    bitwarden::open(&d, &crate::vault_bitwarden::device(), stop)
                        .map(|v| v.entries())
                        .map_err(|error| VaultError::Bitwarden { machine, error })
                })
            }),
            Provider::Passbolt => doc.and_then(crate::vault_passbolt::account).ok_or(not_connected).map(|d| -> Job {
                Box::new(move |stop| {
                    passbolt::open(&d, stop)
                        .map(|v| v.entries())
                        .map_err(|error| VaultError::Passbolt { machine, error })
                })
            }),
            Provider::OnePassword => Ok(Box::new(move |stop| {
                let failed = |error| VaultError::OnePassword { machine: machine.clone(), error };
                let accounts = onepassword::accounts(stop).map_err(failed)?;
                let several = accounts.len() > 1;
                let mut items = Vec::new();
                for a in &accounts {
                    items.extend(onepassword::items(a, several, stop).map_err(failed)?);
                }
                Ok(items)
            })),
            Provider::ProtonPass => Ok(Box::new(move |stop| {
                protonpass::items(stop).map_err(|error| VaultError::ProtonPass { machine, error })
            })),
        };
        let title = tf("Ony.Vault.FailedTitle", &[provider.name()]);
        let close = || vec![Choice::cancel(t("Ony.Vault.Close"))];
        let job = match job {
            Ok(job) => job,
            Err(e) => return dialogs::ask(window, cx, title, e.message(), close()),
        };
        self.wait_for(
            tf("Ony.Vault.ReadingTitle", &[provider.name()]),
            t("Ony.Vault.ReadingBody").to_owned(),
            job,
            move |w, result, window, cx| {
                let entries = match result {
                    None => return,
                    Some(Ok(e)) => e,
                    Some(Err(e)) => return dialogs::ask(window, cx, title, e.message(), close()),
                };
                let ws = cx.entity().downgrade();
                let picker = cx.new(|cx| {
                    EntryPicker::new(ws, provider, PickFor::Quick(quick), (&name, &host), entries, window, cx)
                });
                w.show_picker(picker, window, cx);
            },
            window,
            cx,
        );
    }

    /// Makes `entry` `node`'s entry in `provider`. Its user name is read with its password each
    /// time the connection opens, so it is not copied here.
    pub(crate) fn tag_entry(&mut self, provider: Provider, node: NodeId, entry: &Entry, cx: &mut Context<Self>) {
        match provider {
            Provider::KeePassXc => self.tag_keepass_entry(node, entry, cx),
            Provider::Bitwarden => self.tag_bitwarden_item(node, entry, cx),
            Provider::Passbolt => self.tag_passbolt_resource(node, entry, cx),
            // Named by the manager's own reference, with the item's title beside it for people.
            Provider::OnePassword | Provider::ProtonPass => {
                let (reference, label) = (entry.id.clone(), entry_label(entry));
                self.change(
                    |cons| {
                        if let Some(n) = cons.get_mut(node) {
                            n.set_attr(ony_vault::PROVIDER_ATTRIBUTE, provider.attribute_value());
                            n.set_attr("InheritExternalCredentialProvider", "false");
                            n.set_attr(ony_vault::REFERENCE_ATTRIBUTE, reference);
                            n.set_attr("InheritUserViaAPI", "false");
                            n.set_attr(ENTRY_TITLE_ATTRIBUTE, label);
                        }
                    },
                    cx,
                );
            }
        }
    }

    /// Makes `entry` `node`'s KeePass entry.
    fn tag_keepass_entry(&mut self, node: NodeId, entry: &Entry, cx: &mut Context<Self>) {
        let Some(reference) = Reference::keepass(&entry.id, &entry.title) else { return };
        let reference = reference.to_string();
        // The connection keeps the file's database too, so that it reads from it wherever it
        // is copied or moved to.
        let sealed = self
            .doc()
            .filter(|d| details_of(d, node).is_none())
            .and_then(|d| details(d).and_then(|x| d.encrypt_secret(&x.to_text()).ok()));
        self.change(
            |cons| {
                if let Some(n) = cons.get_mut(node) {
                    n.set_attr(ony_vault::PROVIDER_ATTRIBUTE, Provider::KeePassXc.attribute_value());
                    n.set_attr("InheritExternalCredentialProvider", "false");
                    n.set_attr(ony_vault::REFERENCE_ATTRIBUTE, reference);
                    n.set_attr("InheritUserViaAPI", "false");
                    if let Some(sealed) = sealed {
                        n.set_attr(KEEPASS_ATTRIBUTE, sealed);
                    }
                }
            },
            cx,
        );
    }
}

// --- File › Password Managers ------------------------------------------------------------------

/// The KeePass database form: where the database is, its key file and master password.
pub struct KeePassForm {
    ws: WeakEntity<Workspace>,
    connected: bool,
    pub(crate) database: Entity<InputState>,
    pub(crate) key_file: Entity<InputState>,
    pub(crate) password: Entity<InputState>,
    problem: Option<String>,
    opening: bool,
    _subs: Vec<Subscription>,
}

impl KeePassForm {
    fn new(ws: WeakEntity<Workspace>, current: Option<Details>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let database = cx.new(|cx| InputState::new(window, cx).placeholder(t("Ony.Vault.KeePass.DatabaseHint")));
        let key_file = cx.new(|cx| InputState::new(window, cx).placeholder(t("Ony.Vault.KeePass.KeyFileHint")));
        let password =
            cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(t("Ony.Vault.KeePass.MasterPassword")));
        if let Some(d) = &current {
            database.update(cx, |s, cx| s.set_value(d.database.clone(), window, cx));
            key_file.update(cx, |s, cx| s.set_value(d.key_file.clone().unwrap_or_default(), window, cx));
            password.update(cx, |s, cx| s.set_value(d.password.to_string(), window, cx));
        }
        let subs = [&database, &key_file, &password]
            .into_iter()
            .map(|i| {
                cx.subscribe_in(i, window, |this, _, e: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { .. } = e {
                        this.attempt(window, cx);
                    }
                })
            })
            .collect();
        KeePassForm {
            ws,
            connected: current.is_some(),
            database,
            key_file,
            password,
            problem: None,
            opening: false,
            _subs: subs,
        }
    }

    /// The file dialog, for the database (`key: false`) or the key file.
    fn browse(&mut self, key: bool, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = if key { "Ony.Vault.KeePass.ChooseKeyFile" } else { "Ony.Vault.KeePass.ChooseDatabase" };
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t(prompt).into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let text = keepass::portable(&path);
            let _ = this.update_in(cx, |f, window, cx| {
                let input = if key { f.key_file.clone() } else { f.database.clone() };
                input.update(cx, |s, cx| s.set_value(text, window, cx));
            });
        })
        .detach();
    }

    /// Opens the database with what is typed, and keeps it in the file once it opens.
    pub(crate) fn attempt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.opening {
            return;
        }
        let typed = self.database.read(cx).value().trim().to_owned();
        if typed.is_empty() {
            self.problem = Some(t("Ony.Vault.KeePass.NoDatabase").to_owned());
            return cx.notify();
        }
        let key = self.key_file.read(cx).value().trim().to_owned();
        let details = Details {
            database: keepass::portable(&keepass::local(&typed)),
            key_file: (!key.is_empty()).then(|| keepass::portable(&keepass::local(&key))),
            password: Secret::new(self.password.read(cx).value().to_string()),
        };
        self.opening = true;
        self.problem = None;
        cx.notify();
        let (tx, rx) = futures::channel::oneshot::channel();
        {
            let details = details.clone();
            std::thread::spawn(move || {
                let _ = tx.send(keepass::open(&details).map(|db| db.entries().len()));
            });
        }
        cx.spawn_in(window, async move |this, cx| {
            let Ok(result) = rx.await else { return };
            let _ = this.update_in(cx, |f, window, cx| {
                f.opening = false;
                match result {
                    Ok(count) => {
                        let _ = f.ws.update(cx, |w, cx| w.keep_keepass(Some(&details), cx));
                        window.close_dialog(cx);
                        let body = tf("Ony.Vault.KeePass.Connected", &[&details.database_name(), &count.to_string()]);
                        dialogs::ask(
                            window,
                            cx,
                            t("Ony.Vault.Managers.Title"),
                            body,
                            vec![Choice::cancel(t("Ony.Vault.Close"))],
                        );
                    }
                    Err(e) => {
                        f.problem = Some(keepass_message(&e, ""));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    #[cfg(test)]
    pub(crate) fn is_opening(&self) -> bool {
        self.opening
    }

    #[cfg(test)]
    pub(crate) fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    fn forget(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.ws.update(cx, |w, cx| w.keep_keepass(None, cx));
        window.close_dialog(cx);
    }
}

impl Render for KeePassForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let field = |label: &'static str,
                     input: &Entity<InputState>,
                     browse: Option<(&'static str, bool)>,
                     cx: &mut Context<Self>| {
            div().flex().flex_col().gap_1().child(div().text_sm().child(t(label))).child(
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(div().flex_1().min_w_0().child(Input::new(input).font_family(crate::fonts::MONO)))
                    .when_some(browse, |d, (id, key)| {
                        d.child(
                            Button::new(id)
                                .outline()
                                .label(t("Ony.Vault.KeePass.Browse"))
                                .on_click(cx.listener(move |f, _, window, cx| f.browse(key, window, cx))),
                        )
                    }),
            )
        };
        let database = field("Ony.Vault.KeePass.Database", &self.database, Some(("kp-browse", false)), cx);
        let key_file = field("Ony.Vault.KeePass.KeyFile", &self.key_file, Some(("kp-browse-key", true)), cx);
        let password = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_sm().child(t("Ony.Vault.KeePass.MasterPassword")))
            .child(Input::new(&self.password).mask_toggle().font_family(crate::fonts::MONO));
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(t("Ony.Vault.Managers.Title")))
            .child(Label::new(t("Ony.Vault.KeePass.Intro")).text_sm())
            .child(database)
            .child(key_file)
            .child(password)
            .when_some(self.problem.clone(), |d, p| d.child(div().text_sm().text_color(cx.theme().danger).child(p)))
            .when(self.opening, |d| {
                d.child(div().text_sm().text_color(cx.theme().muted_foreground).child(t("Ony.Vault.KeePass.Opening")))
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap_2()
                    .pt_2()
                    .when(self.connected, |d| {
                        d.child(
                            Button::new("kp-forget")
                                .danger()
                                .label(t("Ony.Vault.KeePass.Forget"))
                                .on_click(cx.listener(|f, _, window, cx| f.forget(window, cx))),
                        )
                    })
                    .child(
                        Button::new("kp-cancel")
                            .label(t("Ony.Vault.Cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("kp-use")
                            .primary()
                            .disabled(self.opening)
                            .label(t("Ony.Vault.KeePass.Use"))
                            .on_click(cx.listener(|f, _, window, cx| f.attempt(window, cx))),
                    ),
            )
    }
}

// --- Choosing a connection's entry -------------------------------------------------------------

/// Ony's own attribute: what a connection's 1Password item was called when it was chosen,
/// for the editor to show; the reference names it by its ids. Only shown, never used to find
/// the item.
pub(crate) const ENTRY_TITLE_ATTRIBUTE: &str = "OnyEntryTitle";

/// "web-01 — Servers": an entry's title and where it is.
fn entry_label(entry: &Entry) -> String {
    match entry.group.last() {
        Some(g) if !g.is_empty() => format!("{} — {g}", entry.title),
        _ => entry.title.clone(),
    }
}

/// The entries of a manager, to search and pick from; those that fit the connection first,
/// then by title.
impl From<NodeId> for PickFor {
    fn from(node: NodeId) -> Self {
        PickFor::Node(node)
    }
}

/// What a connection names `entry` of `provider` with: `UserViaAPI`, and for the managers
/// whose reference carries no title (1Password, Proton Pass), the title to note beside it.
pub(crate) fn reference_of(provider: Provider, entry: &Entry) -> Option<(String, Option<String>)> {
    match provider {
        Provider::KeePassXc => Reference::keepass(&entry.id, &entry.title).map(|r| (r.to_string(), None)),
        Provider::Bitwarden => Reference::bitwarden(&entry.id, &entry.title).map(|r| (r.to_string(), None)),
        Provider::Passbolt => Reference::passbolt(&entry.id, &entry.title).map(|r| (r.to_string(), None)),
        Provider::OnePassword | Provider::ProtonPass => Some((entry.id.clone(), Some(entry_label(entry)))),
    }
}

/// The text of the file's account for `provider`, for the managers Ony opens itself, to seal
/// again on a connection that leaves the file (Quick Connect).
pub(crate) fn account_text(doc: &Document, provider: Provider) -> Option<zeroize::Zeroizing<String>> {
    let attribute = kept_in(provider)?;
    kept(doc, attribute, |text| Some(zeroize::Zeroizing::new(text.to_owned())))
}

/// Where a picked entry goes: a connection of the file, or the Quick Connect questions.
#[derive(Clone)]
pub(crate) enum PickFor {
    Node(NodeId),
    Quick(WeakEntity<crate::quick_dialog::QuickDialog>),
}

pub struct EntryPicker {
    ws: WeakEntity<Workspace>,
    provider: Provider,
    target: PickFor,
    name: String,
    entries: Vec<Entry>,
    /// How many of `entries`, at the top, fit the connection.
    fitting: usize,
    pub(crate) search: Entity<InputState>,
    _sub: Subscription,
}

impl EntryPicker {
    pub(crate) fn new(
        ws: WeakEntity<Workspace>,
        provider: Provider,
        target: impl Into<PickFor>,
        (name, host): (&str, &str),
        entries: Vec<Entry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let target = target.into();
        let mut scored: Vec<(u32, Entry)> = entries.into_iter().map(|e| (entries::fit(&e, name, host), e)).collect();
        // Stable: the database's order (by title) among equals.
        scored.sort_by_key(|s| std::cmp::Reverse(s.0));
        let fitting = scored.iter().take_while(|(s, _)| *s > 0).count();
        let entries = scored.into_iter().map(|(_, e)| e).collect();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t("Ony.Vault.KeePass.Search")));
        let sub = cx.subscribe_in(&search, window, |this, _, e: &InputEvent, window, cx| match e {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => {
                if let Some(i) = this.shown(cx).first().copied() {
                    this.pick(i, window, cx);
                }
            }
            _ => {}
        });
        EntryPicker { ws, provider, target, name: name.to_owned(), entries, fitting, search, _sub: sub }
    }

    /// The indexes of the entries the search finds.
    fn shown(&self, cx: &App) -> Vec<usize> {
        let query = self.search.read(cx).value().to_string();
        (0..self.entries.len()).filter(|i| entries::matches(&self.entries[*i], &query)).collect()
    }

    pub(crate) fn pick(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.entries.get(i).cloned() else { return };
        let provider = self.provider;
        window.close_dialog(cx);
        match self.target.clone() {
            PickFor::Node(node) => {
                let _ = self.ws.update(cx, |w, cx| w.tag_entry(provider, node, &entry, cx));
            }
            PickFor::Quick(quick) => {
                let _ = quick.update(cx, |q, cx| q.use_entry(provider, entry, cx));
            }
        }
    }
}

impl Render for EntryPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self.shown(cx);
        let muted = cx.theme().muted_foreground;
        let rows = shown.iter().map(|&i| {
            let e = &self.entries[i];
            let title = if e.title.is_empty() { t("Ony.Vault.KeePass.Untitled").to_owned() } else { e.title.clone() };
            let mut detail: Vec<String> = Vec::new();
            if !e.username.is_empty() {
                detail.push(e.username.clone());
            }
            if !e.group.is_empty() {
                detail.push(e.group.join(" › "));
            }
            if !e.url.is_empty() {
                detail.push(e.url.clone());
            }
            let me = cx.entity().downgrade();
            ListItem::new(("kp-entry", i))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .items_center()
                        .child(div().truncate().child(title))
                        .when(i < self.fitting, |d| {
                            d.child(div().text_xs().text_color(muted).child(t("Ony.Vault.KeePass.Fits")))
                        }),
                )
                .when(!detail.is_empty(), |d| {
                    d.child(div().text_xs().text_color(muted).truncate().child(detail.join("  ·  ")))
                })
                .on_click(move |_, window, cx| {
                    let _ = me.update(cx, |p, cx| p.pick(i, window, cx));
                })
        });
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tf("Ony.Vault.KeePass.ChooseTitle", &[&self.name])),
            )
            .child(Input::new(&self.search))
            .child(
                div()
                    .id("kp-entries")
                    .flex()
                    .flex_col()
                    .h(px(360.))
                    .overflow_y_scroll()
                    .children(rows)
                    .when(shown.is_empty(), |d| {
                        d.child(div().p_2().text_sm().text_color(muted).child(t("Ony.Vault.KeePass.NoMatches")))
                    }),
            )
            .child(
                div().flex().justify_end().child(
                    Button::new("kp-pick-cancel")
                        .label(t("Ony.Vault.Cancel"))
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                ),
            )
    }
}
