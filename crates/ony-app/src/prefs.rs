// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Ony's preferences: `preferences.json` in the configuration folder, shared by every
//! window. Keys and defaults are mRemoteNXT's (`Preferences.swift`, UserDefaults), so
//! importing its settings is a copy. Keys Ony does not know, such as the RDP and VNC ones
//! before those phases, are kept as they are.

use std::path::{Path, PathBuf};

use gpui_kit::{App, Global};
use ony_core::quick_connect::{HistoryEntry, PROTOCOLS};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

/// mRemoteNXT's `ExternalTool`: a command line with `%Host%`-style macros.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalTool {
    #[serde(default = "new_tool_id")]
    pub id: String,
    pub name: String,
    #[serde(rename = "commandLine")]
    pub command_line: String,
}

fn new_tool_id() -> String {
    ony_core::model::new_id().to_uppercase()
}

impl ExternalTool {
    pub fn new(name: &str, command_line: &str) -> ExternalTool {
        ExternalTool { id: new_tool_id(), name: name.into(), command_line: command_line.into() }
    }
}

/// One file's open tabs, to reopen next time: node Ids and panels, never passwords.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedSessions {
    pub file: String,
    pub items: Vec<SavedItem>,
    #[serde(rename = "selectedNodeID")]
    pub selected_node_id: Option<String>,
    #[serde(default)]
    pub selected_sftp: bool,
    pub selected_panel: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedItem {
    #[serde(rename = "nodeID")]
    pub node_id: String,
    pub sftp: bool,
    pub panel: String,
    /// A terminal tab's nested tabs and splits, when it had more than one pane. Releases
    /// before it ignore it and reopen one terminal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<SavedLayout>,
}

/// A terminal tab's nested tabs, each its layout as `ony_term::layout::Layout::to_text`
/// writes it, and the one shown.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedLayout {
    pub tabs: Vec<String>,
    #[serde(default)]
    pub shown: usize,
}

pub struct Prefs {
    path: Option<PathBuf>,
    values: Map<String, Value>,
}

impl Global for Prefs {}

/// A window's frame, in GPUI's coordinates for the display it is on (top left of that
/// display at 0,0), and the display by its stable UUID.
#[derive(Clone, Debug, PartialEq)]
pub struct SavedFrame {
    pub display: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// The terminal theme mRemoteNXT starts with.
pub const DEFAULT_THEME: &str = "Implicit";

/// Folders by connection id, and this computer's under "".
pub(crate) const LAST_FOLDERS: &str = "filesLastFolders";

impl Prefs {
    pub fn load() -> Prefs {
        let path = ony_platform::paths::Places::detect().map(|p| p.config.join("preferences.json"));
        Prefs::load_from(path)
    }

    pub fn load_from(path: Option<PathBuf>) -> Prefs {
        let values = path
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|d| serde_json::from_slice::<Value>(&d).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        Prefs { path, values }
    }

    pub fn global(cx: &App) -> &Prefs {
        cx.global::<Prefs>()
    }

    /// Changes the preferences and writes them, without redrawing the windows: for what
    /// Ony keeps for itself, such as where the window was.
    pub fn update_quietly(cx: &mut App, f: impl FnOnce(&mut Prefs)) {
        f(cx.global_mut::<Prefs>());
        cx.global::<Prefs>().store();
    }

    /// Changes the preferences and writes them.
    pub fn update(cx: &mut App, f: impl FnOnce(&mut Prefs)) {
        f(cx.global_mut::<Prefs>());
        cx.global::<Prefs>().store();
        cx.refresh_windows();
    }

    fn store(&self) {
        let Some(path) = &self.path else { return };
        if let Some(dir) = path.parent() {
            let _ = ony_platform::paths::create_private_dir(dir);
        }
        if let Ok(text) = serde_json::to_string_pretty(&Value::Object(self.values.clone())) {
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(&tmp, path);
            }
        }
    }

    // MARK: plain values

    pub fn bool(&self, key: &str, default: bool) -> bool {
        self.values.get(key).and_then(Value::as_bool).unwrap_or(default)
    }

    pub fn number(&self, key: &str, default: f64) -> f64 {
        self.values.get(key).and_then(Value::as_f64).unwrap_or(default)
    }

    pub fn string(&self, key: &str, default: &str) -> String {
        self.values.get(key).and_then(Value::as_str).unwrap_or(default).to_owned()
    }

    pub fn set(&mut self, key: &str, value: impl Into<Value>) {
        self.values.insert(key.into(), value.into());
    }

    pub fn remove(&mut self, key: &str) {
        self.values.remove(key);
    }

    // MARK: settings, with mRemoteNXT's defaults

    /// "system", "light" or "dark": the interface's variant, Settings › Appearance.
    pub fn appearance(&self) -> String {
        let a = self.string("appearance", "system");
        if crate::theme::APPEARANCES.contains(&a.as_str()) {
            a
        } else {
            "system".to_owned()
        }
    }
    pub fn language_choice(&self) -> String {
        self.string("languageChoice", ony_i18n::AUTO)
    }
    pub fn terminal_font_size(&self) -> f32 {
        self.number("terminalFontSize", 13.0).clamp(MIN_FONT, MAX_FONT) as f32
    }
    pub fn terminal_theme(&self) -> String {
        self.string("terminalTheme", DEFAULT_THEME)
    }
    pub fn scrollback_lines(&self) -> usize {
        self.number("scrollbackLines", 10_000.0).clamp(0.0, 1_000_000.0) as usize
    }
    pub fn option_as_meta(&self) -> bool {
        self.bool("optionAsMetaKey", false)
    }
    pub fn copy_on_select(&self) -> bool {
        self.bool("copyOnSelect", false)
    }
    /// Terminal sound (Settings › Terminal › Sound): off until turned on.
    pub fn sound_effects(&self) -> bool {
        self.bool("terminalSoundEffects", false)
    }
    pub fn sound_style(&self) -> ony_sound::Style {
        ony_sound::Style::from_key(&self.string("terminalSoundStyle", ony_sound::Style::default().key()))
    }
    /// 0 to 1.
    pub fn sound_effects_volume(&self) -> f32 {
        self.number("terminalSoundEffectsVolume", 0.5).clamp(0.0, 1.0) as f32
    }
    /// View › Mute Sound: silences everything without turning a setting off.
    pub fn sound_muted(&self) -> bool {
        self.bool("terminalSoundMuted", false)
    }
    /// Background music while a terminal is on screen: off until turned on.
    pub fn music(&self) -> bool {
        self.bool("terminalMusic", false)
    }
    pub fn music_mood(&self) -> ony_sound::Mood {
        ony_sound::Mood::from_key(&self.string("terminalMusicMood", ony_sound::Mood::default().key()))
    }
    /// The piece: Generate picks a new one. Kept below 2^53, which a JSON number holds exactly.
    pub fn music_seed(&self) -> u64 {
        self.number("terminalMusicSeed", 1.0).clamp(0.0, 9_007_199_254_740_991.0) as u64
    }
    /// 0 to 1.
    pub fn music_volume(&self) -> f32 {
        self.number("terminalMusicVolume", 0.3).clamp(0.0, 1.0) as f32
    }
    /// Only a terminal in the window with the keyboard is heard; off, a terminal on screen in
    /// any window is.
    pub fn sound_only_while_active(&self) -> bool {
        self.bool("terminalSoundOnlyWhileActive", true)
    }
    /// How a Quick Connect scan goes: how long each address is given to answer, and how
    /// many are tried at once (Settings › General).
    pub fn scan_pace(&self) -> ony_scan::Pace {
        let d = ony_scan::Pace::default();
        let ms = self.number("scanTimeoutMs", d.timeout.as_millis() as f64).max(0.) as u64;
        let at_once = self.number("scanConnectionsAtOnce", d.at_once as f64).max(0.) as usize;
        ony_scan::Pace::new(std::time::Duration::from_millis(ms), at_once)
    }

    /// The width of the connections list beside the tabs, as it was last dragged to.
    pub fn sidebar_width(&self) -> f32 {
        self.number("sidebarWidth", f64::from(SIDEBAR_WIDTH)).clamp(f64::from(MIN_SIDEBAR), f64::from(MAX_SIDEBAR))
            as f32
    }
    pub fn set_sidebar_width(&mut self, width: f32) {
        self.set("sidebarWidth", f64::from(width.round()));
    }
    /// Whether a file's folders open as its `Expanded` attributes say (as mRemoteNG saved
    /// them), rather than all closed.
    pub fn open_saved_folders(&self) -> bool {
        self.bool("openSavedFolders", false)
    }
    pub fn show_protocol(&self) -> bool {
        self.bool("showProtocol", false)
    }
    /// How many quick Tabs open the connection switcher: 2, 3, or 0 for never. Before there
    /// was a choice, `doubleTabSwitcher` false meant never.
    pub fn switcher_tabs(&self) -> u32 {
        match self.values.get("switcherTabs").and_then(Value::as_u64) {
            Some(0) => 0,
            Some(n) => n.clamp(2, 3) as u32,
            None if !self.bool("doubleTabSwitcher", true) => 0,
            None => 2,
        }
    }
    /// Whether a database tab's query tabs are kept with its connection, in the file.
    pub fn save_db_queries(&self) -> bool {
        self.bool("saveDbQueries", true)
    }
    pub fn command_w_closes_tab(&self) -> bool {
        self.bool("commandWClosesTab", true)
    }
    pub fn update_tab_title_from_terminal(&self) -> bool {
        self.bool("updateTabTitleFromTerminal", true)
    }
    pub fn close_tab_on_disconnect(&self) -> bool {
        self.bool("closeTabOnDisconnect", false)
    }
    pub fn reopen_switches_to_tab(&self) -> bool {
        self.bool("reopenSwitchesToTab", false)
    }
    pub fn restore_sessions(&self) -> bool {
        self.bool("restoreSessions", true)
    }
    pub fn restore_windows(&self) -> bool {
        self.bool("restoreWindows", true)
    }
    pub fn autosave_minutes(&self) -> u64 {
        self.number("autosaveMinutes", 5.0).clamp(0.0, 1440.0) as u64
    }
    pub fn backup_keep_count(&self) -> usize {
        self.number("backupKeepCount", ony_platform::files::DEFAULT_BACKUP_KEEP as f64).clamp(0.0, 1000.0) as usize
    }
    /// Whether a master password kept in the secret store is read only after Touch ID (or the
    /// Mac's password).
    pub fn unlock_with_owner(&self) -> bool {
        self.bool("unlockWithTouchId", false)
    }
    /// Minutes without input before an open file locks; 0 never.
    pub fn lock_after_minutes(&self) -> u64 {
        self.number("lockAfterMinutes", 15.0).clamp(0.0, 24.0 * 60.0) as u64
    }
    /// When windows are kept out of screen capture: `shown` (while a password may be on
    /// screen: the master-password notice, any dialog, a question from ssh), `always` or `never`.
    pub fn hide_from_capture(&self) -> String {
        self.string("hideFromCapture", "shown")
    }
    /// Whether open files lock when the screen locks or the machine sleeps.
    pub fn lock_on_screen_lock(&self) -> bool {
        self.bool("lockOnScreenLock", true)
    }
    /// Seconds a copied password stays on the clipboard; 0 keeps it there.
    pub fn clipboard_clear_seconds(&self) -> u64 {
        self.number("clipboardClearSeconds", 30.0).clamp(0.0, 3600.0) as u64
    }
    pub fn tab_bars_hidden(&self) -> bool {
        self.bool("tabBarsHidden", false)
    }

    // MARK: external tools

    /// The external tools; mRemoteNXT's three examples until the list is first changed.
    pub fn external_tools(&self) -> Vec<ExternalTool> {
        match self.values.get("externalTools") {
            Some(v) => serde_json::from_value(v.clone()).unwrap_or_default(),
            None => default_tools(),
        }
    }

    pub fn set_external_tools(&mut self, tools: &[ExternalTool]) {
        if let Ok(v) = serde_json::to_value(tools) {
            self.values.insert("externalTools".into(), v);
        }
    }

    /// The tool an IntApp connection names, matched as mRemoteNG does: by name, ignoring case.
    pub fn external_tool(&self, name: &str) -> Option<ExternalTool> {
        let wanted = name.trim();
        if wanted.is_empty() {
            return None;
        }
        self.external_tools().into_iter().find(|t| t.name.to_lowercase() == wanted.to_lowercase())
    }

    // MARK: windows and sessions

    /// The files open when Ony last quit, in window order.
    pub fn open_documents(&self) -> Vec<PathBuf> {
        self.values
            .get("openDocuments")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(PathBuf::from).collect())
            .unwrap_or_default()
    }

    pub fn set_open_documents(&mut self, paths: &[PathBuf]) {
        let list = paths.iter().map(|p| Value::String(p.display().to_string())).collect();
        self.values.insert("openDocuments".into(), Value::Array(list));
    }

    pub fn last_opened_file(&self) -> Option<PathBuf> {
        self.values.get("lastOpenedFile").and_then(Value::as_str).map(PathBuf::from)
    }

    pub fn set_last_opened_file(&mut self, path: Option<&Path>) {
        match path {
            Some(p) => self.set("lastOpenedFile", p.display().to_string()),
            None => self.remove("lastOpenedFile"),
        }
    }

    fn sessions_key(file: &Path) -> String {
        format!("openSessions:{}", file.display())
    }

    pub fn saved_sessions(&self, file: &Path) -> Option<SavedSessions> {
        let v = self.values.get(&Prefs::sessions_key(file))?;
        let s: SavedSessions = serde_json::from_value(v.clone()).ok()?;
        (Path::new(&s.file) == file).then_some(s)
    }

    /// Everything stored against a document's path follows it to a new one: its saved tabs,
    /// its Git sync interval, its place in the files open at quit, and its being the last one
    /// opened.
    ///
    /// Used when a `confCons.xml` is converted. Nothing may be left naming the old path, or
    /// the next launch opens the XML again and tries to convert it a second time, finding the
    /// file the first conversion made in the way.
    pub fn rename_document(&mut self, old: &Path, new: &Path) {
        self.move_saved_sessions(old, new);
        let every = self.git_sync_minutes(old);
        self.set_git_sync_minutes(old, 0);
        self.set_git_sync_minutes(new, every);
        if self.last_opened_file().as_deref() == Some(old) {
            self.set_last_opened_file(Some(new));
        }
        let open = self.open_documents();
        if open.iter().any(|p| p == old) {
            let moved: Vec<PathBuf> = open.into_iter().map(|p| if p == old { new.to_path_buf() } else { p }).collect();
            self.set_open_documents(&moved);
        }
    }

    /// Moves a file's saved tabs to a new path, rewriting the `file` field inside them, which
    /// [`saved_sessions`](Self::saved_sessions) checks against the key. Without this a
    /// converted document opens with no tabs and the old entry is left behind for good.
    fn move_saved_sessions(&mut self, old: &Path, new: &Path) {
        let Some(mut sessions) = self.saved_sessions(old) else {
            // Nothing stored under the old path. Any stale entry at the new one would be
            // another document's, so it is left alone.
            return;
        };
        sessions.file = new.display().to_string();
        self.set_saved_sessions(old, None);
        self.set_saved_sessions(new, Some(&sessions));
    }

    pub fn set_saved_sessions(&mut self, file: &Path, sessions: Option<&SavedSessions>) {
        let key = Prefs::sessions_key(file);
        match sessions.and_then(|s| serde_json::to_value(s).ok()) {
            Some(v) => self.values.insert(key, v),
            None => self.values.remove(&key),
        };
    }

    // MARK: the file manager

    /// The folder last shown of a connection (its id), or of this computer.
    pub fn last_folder(&self, connection: Option<&str>) -> Option<String> {
        let folder = self.values.get(LAST_FOLDERS)?.get(connection.unwrap_or_default())?;
        folder.as_str().map(str::to_owned)
    }

    pub fn set_last_folder(&mut self, connection: Option<&str>, folder: &str) {
        let folders = self.values.entry(LAST_FOLDERS).or_insert_with(|| Value::Object(Default::default()));
        if let Some(folders) = folders.as_object_mut() {
            folders.insert(connection.unwrap_or_default().to_owned(), folder.into());
        }
    }

    // MARK: Quick Connect

    /// The Quick Connects made, newest first.
    pub fn quick_connect_history(&self) -> Vec<HistoryEntry> {
        self.values
            .get("quickConnectHistory")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(|e| {
                        Some(HistoryEntry::new(e.get("address")?.as_str()?, e.get("protocolType")?.as_str()?))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn set_quick_connect_history(&mut self, history: &[HistoryEntry]) {
        let list: Vec<Value> =
            history.iter().map(|e| json!({ "address": e.address, "protocolType": e.protocol })).collect();
        self.values.insert("quickConnectHistory".into(), Value::Array(list));
    }

    /// The protocol the field starts on: the one last connected with, RDP at first.
    pub fn quick_connect_protocol(&self) -> String {
        self.values
            .get("quickConnectProtocol")
            .and_then(Value::as_str)
            .filter(|p| PROTOCOLS.contains(p))
            .unwrap_or("RDP")
            .to_owned()
    }

    pub fn set_quick_connect_protocol(&mut self, protocol: &str) {
        self.set("quickConnectProtocol", protocol);
    }
    /// How a Quick Connect over SSH signs in: "auto", "password", "key" or "agent", as the
    /// editor's `OnySSHAuth`.
    pub fn quick_connect_ssh_auth(&self) -> String {
        self.string("onyQuickConnectSSHAuth", "auto")
    }
    /// The key file a Quick Connect over SSH signs in with, when it uses a key.
    pub fn quick_connect_identity(&self) -> String {
        self.string("onyQuickConnectIdentityFile", "")
    }

    // MARK: RDP, with mRemoteNXT's keys and defaults

    /// "ask", "strict" or "acceptAll".
    /// Whether master passwords and key passphrases are kept in the system's secret store
    /// (the Keychain on macOS, off there unless turned on).
    pub fn use_keychain(&self) -> bool {
        self.bool("useKeychain", ony_platform::secrets::DEFAULT_ENABLED)
    }

    /// The certificate trusted for an HTTPS host the system does not vouch for, as its
    /// SHA-256 fingerprint. mRemoteNXT's `trustedCertificates`, host (lowercase) to
    /// fingerprint, so an imported list applies as it is.
    pub fn trusted_certificate(&self, host: &str) -> Option<String> {
        let all = self.values.get("trustedCertificates")?.as_object()?;
        all.get(&host.to_ascii_lowercase())?.as_str().map(str::to_owned)
    }

    pub fn trust_certificate(&mut self, host: &str, fingerprint: &str) {
        let mut all = self.values.get("trustedCertificates").and_then(Value::as_object).cloned().unwrap_or_default();
        all.insert(host.to_ascii_lowercase(), Value::String(fingerprint.to_owned()));
        self.values.insert("trustedCertificates".into(), Value::Object(all));
    }

    /// How often a file in a Git working copy syncs by itself, in minutes; 0 is by hand
    /// (git_sync.rs). `gitSync`, path to minutes: the computer's choice, not the file's.
    pub fn git_sync_minutes(&self, file: &Path) -> u64 {
        let all = self.values.get("gitSync").and_then(Value::as_object);
        all.and_then(|m| m.get(&file.display().to_string())).and_then(Value::as_u64).unwrap_or(0)
    }

    pub fn set_git_sync_minutes(&mut self, file: &Path, minutes: u64) {
        let mut all = self.values.get("gitSync").and_then(Value::as_object).cloned().unwrap_or_default();
        if minutes == 0 {
            all.remove(&file.display().to_string());
        } else {
            all.insert(file.display().to_string(), Value::from(minutes));
        }
        self.values.insert("gitSync".into(), Value::Object(all));
    }

    /// Where the main window was last: see `app::place_window`.
    pub fn main_window_frame(&self) -> Option<SavedFrame> {
        let v = self.values.get("mainWindowFrame")?;
        let n = |k: &str| v.get(k).and_then(Value::as_f64).map(|x| x as f32);
        Some(SavedFrame {
            display: v.get("display")?.as_str()?.to_owned(),
            x: n("x")?,
            y: n("y")?,
            width: n("width")?,
            height: n("height")?,
        })
    }

    pub fn set_main_window_frame(&mut self, f: &SavedFrame) {
        let v = serde_json::json!({"display": f.display, "x": f.x, "y": f.y, "width": f.width, "height": f.height});
        self.values.insert("mainWindowFrame".into(), v);
    }

    /// Whether Ony quits when its last window closes. On by default, as on Windows and
    /// Linux; off, a Mac Ony stays in the Dock with no window, as mRemoteNXT does.
    pub fn quit_after_last_window(&self) -> bool {
        self.bool("quitAfterLastWindowClosed", true)
    }

    pub fn rdp_server_verification(&self) -> String {
        self.string("rdpServerVerification", "ask")
    }
    pub fn rdp_option_sends_alt(&self) -> bool {
        self.bool("rdpOptionSendsAlt", true)
    }
    /// "both", "left" or "right".
    pub fn rdp_command_as_ctrl(&self) -> String {
        self.string("rdpCommandAsCtrl", "both")
    }
    /// Typing by key position once the server knows the layout (needed by PowerShell).
    /// macOS only: elsewhere GPUI reports no key position to announce a layout for, so
    /// typing goes out as characters (see `rdp_view::RdpView::apply_prefs`).
    #[cfg(target_os = "macos")]
    pub fn rdp_scancode_typing(&self) -> bool {
        self.bool("rdpScancodeTyping", true)
    }
    /// The keyboard layout RDP sessions are given: "auto" (the default), or a Windows layout
    /// as eight hex digits (`ony_rdp::keys::LayoutChoice`). A connection can choose its own.
    pub fn rdp_keyboard_layout(&self) -> String {
        self.string("rdpKeyboardLayout", "auto")
    }
    /// Whether an RDP connection's 15- or 16-bit colour is used as it says. Off: those
    /// connect at 32 bits, with the graphics pipeline (mRemoteNG's default is 16 bits, which
    /// most connections carry without anyone having chosen it).
    pub fn rdp_use_connection_color_depth(&self) -> bool {
        self.bool("rdpUseConnectionColorDepth", false)
    }

    /// Moving the pointer in an RDP session while nobody is using it, so the remote desktop
    /// does not lock itself. Off unless asked for: it defeats a lock someone may have set.
    pub fn rdp_keep_awake(&self) -> bool {
        self.bool("rdpKeepAwake", false)
    }
    /// The session at the tab's size in Retina pixels rather than in points.
    pub fn rdp_optimize_for_retina(&self) -> bool {
        self.bool("rdpOptimizeForRetina", true)
    }
    /// The folder shared with sessions whose connection asks for drives but names none.
    pub fn shared_folder_path(&self) -> String {
        self.string("sharedFolderPath", "")
    }
    pub fn diagnostic_logging(&self) -> bool {
        self.bool("diagnosticLogging", false)
    }
    /// Text goes both ways between this computer and every VNC server (mRemoteNXT's key).
    pub fn vnc_clipboard(&self) -> bool {
        self.bool("vncClipboard", true)
    }
    /// Hosts found too old for the graphics pipeline, lowercased. Kept here, not in the
    /// file: mRemoteNG drops attributes it does not know.
    pub fn legacy_graphics_hosts(&self) -> Vec<String> {
        self.values
            .get("legacyGraphicsHosts")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
            .unwrap_or_default()
    }
    pub fn add_legacy_graphics_host(&mut self, host: &str) {
        let host = host.to_lowercase();
        let mut all = self.legacy_graphics_hosts();
        if host.is_empty() || all.contains(&host) {
            return;
        }
        all.push(host);
        self.set("legacyGraphicsHosts", all);
    }
}

/// The connections list: as wide as it always was until it is dragged, and never so narrow
/// that a name is only "…" nor so wide that the tabs have no room.
pub const SIDEBAR_WIDTH: f32 = 260.0;
pub const MIN_SIDEBAR: f32 = 160.0;
pub const MAX_SIDEBAR: f32 = 720.0;
pub const MIN_FONT: f64 = 8.0;
pub const MAX_FONT: f64 = 36.0;

/// mRemoteNXT's starting tools, with the commands of the system Ony runs on.
fn default_tools() -> Vec<ExternalTool> {
    let ping = if cfg!(windows) { "ping -n 5 %Host%" } else { "ping -c 5 %Host%" };
    let trace = if cfg!(windows) { "tracert %Host%" } else { "traceroute %Host%" };
    let browse = if cfg!(target_os = "macos") {
        "open http://%Host%"
    } else if cfg!(windows) {
        "start http://%Host%"
    } else {
        "xdg-open http://%Host%"
    };
    vec![
        ExternalTool::new("Ping", ping),
        ExternalTool::new("Traceroute", trace),
        ExternalTool::new("Open in browser", browse),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scan_pace_comes_from_settings_within_its_limits() {
        let mut p = Prefs::load_from(None);
        assert_eq!(p.scan_pace(), ony_scan::Pace::default(), "nothing set: the defaults");
        p.set("scanTimeoutMs", 3000);
        p.set("scanConnectionsAtOnce", 8);
        let pace = p.scan_pace();
        assert_eq!((pace.timeout, pace.at_once), (std::time::Duration::from_secs(3), 8));
        // A value edited by hand past the limits is brought back inside them.
        p.set("scanTimeoutMs", -5);
        p.set("scanConnectionsAtOnce", 100_000);
        let pace = p.scan_pace();
        assert_eq!((pace.timeout, pace.at_once), (ony_scan::Pace::LEAST_TIMEOUT, ony_scan::Pace::MOST_AT_ONCE));
    }

    #[test]
    fn keeps_unknown_keys_and_reads_mremotenxt_values() {
        let dir = std::env::temp_dir().join(format!("ony-prefs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("preferences.json");
        std::fs::write(&path, r#"{"rdpScancodeTyping": false, "terminalFontSize": 15, "externalTools": [{"id":"A","name":"SSH copy","commandLine":"ssh-copy-id %Username%@%Host%"}]}"#).unwrap();
        let mut p = Prefs::load_from(Some(path.clone()));
        assert_eq!(p.terminal_font_size(), 15.0);
        assert_eq!(p.external_tool("ssh COPY").unwrap().command_line, "ssh-copy-id %Username%@%Host%");
        p.set("scrollbackLines", 500);
        let file = PathBuf::from("/x/confCons.xml");
        let s = SavedSessions {
            file: "/x/confCons.xml".into(),
            items: vec![SavedItem { node_id: "n1".into(), sftp: true, panel: "General".into(), layout: None }],
            ..Default::default()
        };
        p.set_saved_sessions(&file, Some(&s));
        p.store();
        let back = Prefs::load_from(Some(path));
        assert!(!back.bool("rdpScancodeTyping", true));
        assert_eq!(back.scrollback_lines(), 500);
        assert_eq!(back.saved_sessions(&file), Some(s));
        assert!(back.saved_sessions(Path::new("/other.xml")).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A converted document keeps its tabs. The `file` field inside the entry is rewritten
    /// too, because `saved_sessions` checks it against the key and would otherwise return
    /// nothing for a document whose tabs are right there.
    #[test]
    fn a_converted_file_takes_its_saved_tabs_with_it() {
        let mut p = Prefs::load_from(None);
        let (old, new) = (PathBuf::from("/x/confCons.xml"), PathBuf::from("/x/confCons.ony"));
        let sessions = SavedSessions {
            file: old.display().to_string(),
            items: vec![SavedItem { node_id: "n1".into(), sftp: false, panel: "General".into(), layout: None }],
            selected_node_id: Some("n1".into()),
            ..Default::default()
        };
        p.set_saved_sessions(&old, Some(&sessions));
        p.set_last_opened_file(Some(&old));
        p.set_open_documents(&[PathBuf::from("/y/other.ony"), old.clone()]);

        p.rename_document(&old, &new);
        assert!(p.saved_sessions(&old).is_none(), "the old entry was left behind");
        // Nothing is left naming the file that was converted.
        assert_eq!(p.last_opened_file().as_deref(), Some(new.as_path()));
        assert_eq!(p.open_documents(), vec![PathBuf::from("/y/other.ony"), new.clone()]);
        let moved = p.saved_sessions(&new).expect("the tabs moved");
        assert_eq!(moved.file, new.display().to_string(), "the file field was not rewritten");
        assert_eq!(moved.items, sessions.items);
        assert_eq!(moved.selected_node_id, sessions.selected_node_id);
    }

    /// With nothing stored under the old path there is nothing to move, and any entry at the
    /// new path belongs to another document and is left as it is.
    #[test]
    fn moving_tabs_that_are_not_there_disturbs_nothing() {
        let mut p = Prefs::load_from(None);
        let (old, new) = (PathBuf::from("/x/a.xml"), PathBuf::from("/x/a.ony"));
        let theirs = SavedSessions { file: new.display().to_string(), ..Default::default() };
        p.set_saved_sessions(&new, Some(&theirs));
        let others = vec![PathBuf::from("/y/other.ony")];
        p.set_open_documents(&others);
        p.set_last_opened_file(Some(Path::new("/y/other.ony")));

        p.rename_document(&old, &new);
        assert_eq!(p.saved_sessions(&new), Some(theirs));
        // Another document's entries are not touched.
        assert_eq!(p.open_documents(), others);
        assert_eq!(p.last_opened_file(), Some(PathBuf::from("/y/other.ony")));
    }
}
