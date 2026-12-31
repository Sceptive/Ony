// SPDX-License-Identifier: GPL-2.0-or-later
// Ony. Ported from mRemoteNXT's Model.swift, Copyright (c) 2026 Razvan Cremenescu.

//! The connection tree of a `confCons.xml`: folders and connections, each with every
//! attribute the file had, used here or not, so that saving loses nothing.

use std::collections::BTreeMap;

/// A handle to a node of one [`ConfCons`]. Stays valid while the node is in the document,
/// moved or not; a handle to a removed node is refused by every accessor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(usize);

/// One folder (`Type="Container"`) or connection.
#[derive(Clone, Debug)]
pub struct Node {
    id: String,
    is_container: bool,
    /// Every XML attribute as the file has it, after the repairs on read.
    pub attributes: BTreeMap<String, String>,
    /// The text of a `<PluginData>` child (schema 2.8): settings of mRemoteNG plugins that
    /// have to be written back, or saving would delete them.
    pub plugin_data: Option<String>,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
}

impl Node {
    /// A node with `name` and `id` written into its attributes, as the file carries them.
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        is_container: bool,
        mut attributes: BTreeMap<String, String>,
    ) -> Node {
        let id = id.into();
        attributes.insert("Name".into(), name.into());
        attributes.insert("Id".into(), id.clone());
        Node { id, is_container, attributes, plugin_data: None, parent: None, children: Vec::new() }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn is_container(&self) -> bool {
        self.is_container
    }

    pub fn name(&self) -> &str {
        self.attributes.get("Name").map(String::as_str).unwrap_or("(no name)")
    }

    pub fn attr(&self, key: &str) -> Option<&str> {
        self.attributes.get(key).map(String::as_str)
    }

    pub fn set_attr(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.attributes.insert(key.into(), value.into());
    }
}

/// Attribute holding the Id of the connection to reach this one through (`ssh -J`).
/// mRemoteNG has no such field; the name is mRemoteNXT's, and Ony keeps it because files
/// already carry it. Saving the file from mRemoteNG on Windows drops it.
pub const JUMP_CONNECTION_ATTRIBUTE: &str = "NXTJumpConnectionId";

/// Ony's colour for the node's icon, `#RRGGBB`; without it the icon takes the text colour
/// around it. mRemoteNG has no such field: like the other `Ony*` attributes it is kept by
/// mRemoteNXT and dropped when mRemoteNG on Windows saves the file.
pub const ICON_COLOR_ATTRIBUTE: &str = "OnyIconColor";
pub const INHERIT_ICON_COLOR_ATTRIBUTE: &str = "InheritOnyIconColor";

/// Ony's "keep the remote desktop awake" for one connection: "true" or "false". Without it
/// the setting in Settings decides, which is what most connections do. mRemoteNG has no such
/// field: like the other `Ony*` attributes it is kept by mRemoteNXT and dropped when
/// mRemoteNG on Windows saves the file.
pub const KEEP_AWAKE_ATTRIBUTE: &str = "OnyRdpKeepAwake";
pub const INHERIT_KEEP_AWAKE_ATTRIBUTE: &str = "InheritOnyRdpKeepAwake";

/// Ony's keyboard layout for one RDP connection or folder: "auto", or a Windows layout (KLID)
/// as eight hex digits, such as "0001041F" for Turkish F. Without it the layout chosen in
/// Settings is used. Kept by an Ony that does not know it, as every attribute is.
pub const KEYBOARD_LAYOUT_ATTRIBUTE: &str = "OnyRdpKeyboardLayout";
pub const INHERIT_KEYBOARD_LAYOUT_ATTRIBUTE: &str = "InheritOnyRdpKeyboardLayout";

/// Ony's terminal sound for one connection or folder: "off" silences its terminal tabs, effects
/// and music both. Anything else, or nothing, leaves it to Settings. It can only silence: a file
/// cannot turn sound on for a computer whose Settings have it off. Kept by an Ony that does not
/// know it, as every attribute is.
pub const TERM_SOUND_ATTRIBUTE: &str = "OnyTermSound";
pub const INHERIT_TERM_SOUND_ATTRIBUTE: &str = "InheritOnyTermSound";

/// The database protocols, named as mRemoteNG names its own. A file without database support
/// keeps them as text, as it keeps any protocol it does not know.
pub const DATABASE_PROTOCOLS: [&str; 5] = ["SQLServer", "PostgreSQL", "Oracle", "SQLite", "MySQL"];

/// A database connection's database: the one to start in (SQL Server, PostgreSQL), the
/// service name (Oracle) or the file (SQLite).
pub const DB_NAME_ATTRIBUTE: &str = "OnyDbName";
pub const INHERIT_DB_NAME_ATTRIBUTE: &str = "InheritOnyDbName";
/// `require` (what no value means), `prefer` or `off`.
pub const DB_TLS_ATTRIBUTE: &str = "OnyDbTls";
pub const INHERIT_DB_TLS_ATTRIBUTE: &str = "InheritOnyDbTls";
/// "true": accept a server certificate that does not verify.
pub const DB_TRUST_CERT_ATTRIBUTE: &str = "OnyDbTrustCert";
pub const INHERIT_DB_TRUST_CERT_ATTRIBUTE: &str = "InheritOnyDbTrustCert";
/// PostgreSQL with the certificate trusted: the SHA-256 (lower-case hex) of the certificate the
/// server first showed, which Ony accepts from then on and no other. Empty or absent: the next
/// one shown is remembered. Not inherited: it belongs to one server.
pub const DB_CERTIFICATE_ATTRIBUTE: &str = "OnyDbCertificate";
/// "true": the connection only reads.
pub const DB_READ_ONLY_ATTRIBUTE: &str = "OnyDbReadOnly";
pub const INHERIT_DB_READ_ONLY_ATTRIBUTE: &str = "InheritOnyDbReadOnly";
/// The query tabs of a database connection's tab, as it was left: JSON that Ony's database
/// tab writes and reads back (`{"active":0,"tabs":[{"name":"…","sql":"…","file":"…"}]}`).
/// Not inherited: queries belong to one connection. Like the other `Ony*` attributes, kept by
/// mRemoteNXT and dropped when mRemoteNG on Windows saves the file.
pub const DB_QUERIES_ATTRIBUTE: &str = "OnyDbQueries";

/// SMB (Ony): the share a pane starts in; none starts at the list of the server's shares.
pub const SMB_SHARE_ATTRIBUTE: &str = "OnySmbShare";
pub const INHERIT_SMB_SHARE_ATTRIBUTE: &str = "InheritOnySmbShare";
/// SMB: the folder in that share to start in, `/` or `\` between its parts.
pub const SMB_FOLDER_ATTRIBUTE: &str = "OnySmbFolder";
pub const INHERIT_SMB_FOLDER_ATTRIBUTE: &str = "InheritOnySmbFolder";
/// SMB: `require` (what no value means), `prefer` or `off`.
pub const SMB_ENCRYPT_ATTRIBUTE: &str = "OnySmbEncrypt";
pub const INHERIT_SMB_ENCRYPT_ATTRIBUTE: &str = "InheritOnySmbEncrypt";

/// `#RRGGBB`, upper case, from a colour written by hand or by another tool: `#rgb`,
/// `rrggbb` and lower case are accepted. Anything else is not a colour.
pub fn normalize_color(value: &str) -> Option<String> {
    let hex = value.trim().trim_start_matches('#');
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let full: String = match hex.len() {
        3 => hex.chars().flat_map(|c| [c, c]).collect(),
        6 => hex.to_owned(),
        _ => return None,
    };
    Some(format!("#{}", full.to_ascii_uppercase()))
}

/// Ony: how [`ConfCons::sort_folder`] orders a folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortBy {
    /// A–Z by name, folders and connections mixed, case ignored: the toolbar's Sort, for
    /// one folder.
    Name,
    /// By the address a connection connects to: IPv4 addresses first, in numeric order
    /// (10.0.0.9 before 10.0.0.10), then IPv6, then host names A–Z, then connections with
    /// no host. Folders have no address and come last, by name.
    Address,
}

/// Ony: which way [`ConfCons::sort_folder`] sorted. Descending is the whole order turned
/// round: by IP, the highest address first and the folders at the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortOrder {
    Ascending,
    Descending,
}

/// Where a row sorts; see [`SortBy`]. The name breaks ties, so equal addresses read A–Z.
fn sort_key(cons: &ConfCons, n: NodeId, by: SortBy) -> (u8, u128, String, String) {
    let name = cons.get(n).map(|x| x.name().to_lowercase()).unwrap_or_default();
    if by == SortBy::Name {
        return (0, 0, String::new(), name);
    }
    if cons.get(n).is_some_and(|x| x.is_container) {
        return (4, 0, String::new(), name);
    }
    let host = cons.hostname(n);
    // An address may be written in brackets, as IPv6 is in a URL.
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    match bare.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(a)) => (0, u128::from(u32::from(a)), String::new(), name),
        Ok(std::net::IpAddr::V6(a)) => (1, u128::from(a), String::new(), name),
        Err(_) if !host.is_empty() => (2, 0, host.to_lowercase(), name),
        Err(_) => (3, 0, String::new(), name),
    }
}

/// A `confCons.xml` document: the root's encryption settings and the tree of nodes.
#[derive(Clone, Debug)]
pub struct ConfCons {
    pub encryption_engine: String,
    pub block_cipher_mode: String,
    pub kdf_iterations: i64,
    /// How the keys are made: PBKDF2-SHA1 unless a `.ony` says Argon2id.
    pub kdf: crate::keys::Kdf,
    /// The file key's salt (`keySalt` in a `.ony`); see `crate::keys`.
    pub key_salt: Option<[u8; 16]>,
    pub full_file_encryption: bool,
    /// The root `Protected` blob: the marker sealed under the master password.
    pub protected: String,
    pub conf_version: String,
    /// `.ony` header settings this Ony does not know, each as its lines stood in the file, kept
    /// so that saving here does not take away what a newer Ony wrote.
    pub unknown_settings: Vec<String>,
    /// Nodes whose Id was rewritten on load because an earlier node already had it.
    pub repaired_duplicate_ids: usize,
    slots: Vec<Option<Node>>,
    roots: Vec<NodeId>,
}

impl ConfCons {
    pub fn new(
        encryption_engine: impl Into<String>,
        block_cipher_mode: impl Into<String>,
        kdf_iterations: i64,
        full_file_encryption: bool,
        protected: impl Into<String>,
        conf_version: impl Into<String>,
    ) -> ConfCons {
        ConfCons {
            encryption_engine: encryption_engine.into(),
            block_cipher_mode: block_cipher_mode.into(),
            kdf_iterations,
            kdf: crate::keys::Kdf::Pbkdf2Sha1,
            key_salt: None,
            full_file_encryption,
            protected: protected.into(),
            conf_version: conf_version.into(),
            repaired_duplicate_ids: 0,
            unknown_settings: Vec::new(),
            slots: Vec::new(),
            roots: Vec::new(),
        }
    }

    // MARK: tree

    /// Puts a node into the document without placing it in the tree; see `append`.
    pub fn insert(&mut self, mut node: Node) -> NodeId {
        node.parent = None;
        node.children.clear();
        self.slots.push(Some(node));
        NodeId(self.slots.len() - 1)
    }

    /// Places `node` under `parent` (or at the top level for `None`), at `index` or last.
    /// A node already in the tree is moved. Refused (false) when it would put a node inside
    /// itself, or a handle is stale.
    pub fn place(&mut self, node: NodeId, parent: Option<NodeId>, index: Option<usize>) -> bool {
        if self.get(node).is_none() {
            return false;
        }
        if let Some(p) = parent {
            if self.get(p).is_none() || p == node || self.is_descendant(p, node) {
                return false;
            }
        }
        self.detach(node);
        let list = match parent {
            Some(p) => &mut self.slot_mut(p).children,
            None => &mut self.roots,
        };
        let at = index.filter(|i| *i <= list.len()).unwrap_or(list.len());
        list.insert(at, node);
        self.slot_mut(node).parent = parent;
        true
    }

    /// Takes a node and everything under it out of the document.
    pub fn remove(&mut self, node: NodeId) {
        if self.get(node).is_none() {
            return;
        }
        self.detach(node);
        let mut pending = vec![node];
        while let Some(n) = pending.pop() {
            if let Some(gone) = self.slots[n.0].take() {
                pending.extend(gone.children);
            }
        }
    }

    fn detach(&mut self, node: NodeId) {
        match self.slot_mut(node).parent.take() {
            Some(p) => self.slot_mut(p).children.retain(|c| *c != node),
            None => self.roots.retain(|c| *c != node),
        }
    }

    fn slot_mut(&mut self, node: NodeId) -> &mut Node {
        self.slots[node.0].as_mut().expect("node handle checked by the caller")
    }

    pub fn get(&self, node: NodeId) -> Option<&Node> {
        self.slots.get(node.0).and_then(Option::as_ref)
    }

    pub fn get_mut(&mut self, node: NodeId) -> Option<&mut Node> {
        self.slots.get_mut(node.0).and_then(Option::as_mut)
    }

    pub fn roots(&self) -> &[NodeId] {
        &self.roots
    }

    pub fn children(&self, node: NodeId) -> &[NodeId] {
        self.get(node).map(|n| n.children.as_slice()).unwrap_or(&[])
    }

    pub fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.get(node).and_then(|n| n.parent)
    }

    /// Whether `ancestor` is above `node` in the tree.
    pub fn is_descendant(&self, node: NodeId, ancestor: NodeId) -> bool {
        let mut p = self.parent(node);
        while let Some(cur) = p {
            if cur == ancestor {
                return true;
            }
            p = self.parent(cur);
        }
        false
    }

    /// Every node in the tree, depth first, folders included.
    pub fn all_nodes(&self) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack: Vec<NodeId> = self.roots.iter().rev().copied().collect();
        while let Some(n) = stack.pop() {
            out.push(n);
            stack.extend(self.children(n).iter().rev().copied());
        }
        out
    }

    pub fn find_by_id(&self, id: &str) -> Option<NodeId> {
        self.all_nodes().into_iter().find(|n| self.get(*n).is_some_and(|x| x.id == id))
    }

    /// A copy of `node` and everything under it with fresh Ids, not yet placed in the tree.
    pub fn deep_copy(&mut self, node: NodeId, name: Option<&str>) -> Option<NodeId> {
        let source = self.get(node)?.clone();
        let mut attributes = source.attributes.clone();
        let name = name.map(str::to_owned).unwrap_or_else(|| source.name().to_owned());
        attributes.insert("Name".into(), name.clone());
        let mut copied = Node::new(new_id(), name, source.is_container, attributes);
        copied.plugin_data = source.plugin_data.clone();
        let copy = self.insert(copied);
        for child in source.children {
            if let Some(c) = self.deep_copy(child, None) {
                self.place(c, Some(copy), None);
            }
        }
        Some(copy)
    }

    /// mRemoteNXT's Sort: at every level everything sorts A–Z by name, folders and
    /// connections mixed together, case ignored and no locale, like Windows sorts them.
    pub fn sort_alphabetical(&mut self) {
        fn key(cons: &ConfCons, n: NodeId) -> String {
            cons.get(n).map(|x| x.name().to_lowercase()).unwrap_or_default()
        }
        let containers: Vec<NodeId> =
            self.all_nodes().into_iter().filter(|n| self.get(*n).is_some_and(|x| x.is_container)).collect();
        for c in containers {
            let mut kids = std::mem::take(&mut self.slot_mut(c).children);
            kids.sort_by_cached_key(|n| key(self, *n));
            self.slot_mut(c).children = kids;
        }
        let mut roots = std::mem::take(&mut self.roots);
        roots.sort_by_cached_key(|n| key(self, *n));
        self.roots = roots;
    }

    /// Ony: sorts what is in one folder, and in every folder below it, as [`SortBy`] says.
    /// The rest of the tree keeps its order.
    ///
    /// Ascending, unless all of it is in ascending order already: then descending, so the
    /// same choice made twice turns the order round, and a third time back again. Returns
    /// the order it sorted in, or None for a node that is not a folder.
    pub fn sort_folder(&mut self, folder: NodeId, by: SortBy) -> Option<SortOrder> {
        if !self.get(folder).is_some_and(|x| x.is_container) {
            return None;
        }
        let mut folders = vec![folder];
        let mut i = 0;
        while i < folders.len() {
            let below: Vec<NodeId> = self
                .children(folders[i])
                .iter()
                .copied()
                .filter(|n| self.get(*n).is_some_and(|x| x.is_container))
                .collect();
            folders.extend(below);
            i += 1;
        }
        let ascending_already = folders.iter().all(|f| {
            let keys: Vec<_> = self.children(*f).iter().map(|n| sort_key(self, *n, by)).collect();
            keys.windows(2).all(|pair| pair[0] <= pair[1])
        });
        let order = if ascending_already { SortOrder::Descending } else { SortOrder::Ascending };
        for f in folders {
            let mut kids = std::mem::take(&mut self.slot_mut(f).children);
            // Stable, so rows that compare equal keep the order they had.
            match order {
                SortOrder::Ascending => kids.sort_by_cached_key(|n| sort_key(self, *n, by)),
                SortOrder::Descending => kids.sort_by_cached_key(|n| std::cmp::Reverse(sort_key(self, *n, by))),
            }
            self.slot_mut(f).children = kids;
        }
        Some(order)
    }

    // MARK: attributes, with inheritance

    /// Whether the value behind `inherit_key` comes from a folder above. At the top of the
    /// tree there is nothing to inherit from, whatever the flag says.
    pub fn inherits(&self, node: NodeId, inherit_key: &str) -> bool {
        self.get(node).is_some_and(|n| n.parent.is_some() && n.attr(inherit_key) == Some("true"))
    }

    /// The folder an inherited value comes from: up the tree for as long as each folder
    /// inherits it too, the walk `resolved` makes. None when the node has its own.
    pub fn inherit_source(&self, node: NodeId, inherit_key: &str) -> Option<NodeId> {
        if !self.inherits(node, inherit_key) {
            return None;
        }
        let mut folder = self.parent(node)?;
        while self.get(folder)?.attr(inherit_key) == Some("true") {
            match self.parent(folder) {
                Some(up) => folder = up,
                None => break,
            }
        }
        Some(folder)
    }

    /// An attribute, following `Inherit<flag>="true"` up to the folder it comes from.
    pub fn resolved(&self, node: NodeId, key: &str, inherit_key: &str) -> Option<&str> {
        let n = self.get(node)?;
        if n.attr(inherit_key) == Some("true") {
            if let Some(p) = n.parent {
                return self.resolved(p, key, inherit_key);
            }
        }
        n.attr(key)
    }

    pub fn protocol_type(&self, n: NodeId) -> &str {
        self.resolved(n, "Protocol", "InheritProtocol").unwrap_or("RDP")
    }

    /// mRemoteNG has no InheritHostname. Trimmed: a host pasted with a stray line break
    /// used to reach ssh that way.
    pub fn hostname(&self, n: NodeId) -> &str {
        self.get(n).and_then(|x| x.attr("Hostname")).unwrap_or("").trim()
    }

    pub fn port(&self, n: NodeId) -> i64 {
        self.resolved(n, "Port", "InheritPort")
            .and_then(swift_int)
            .unwrap_or_else(|| default_port(self.protocol_type(n)))
    }

    pub fn username(&self, n: NodeId) -> &str {
        self.resolved(n, "Username", "InheritUsername").unwrap_or("")
    }

    pub fn domain(&self, n: NodeId) -> &str {
        self.resolved(n, "Domain", "InheritDomain").unwrap_or("")
    }

    pub fn encrypted_password(&self, n: NodeId) -> &str {
        self.resolved(n, "Password", "InheritPassword").unwrap_or("")
    }

    pub fn putty_session(&self, n: NodeId) -> &str {
        self.resolved(n, "PuttySession", "InheritPuttySession").unwrap_or("")
    }

    /// Schema 2.6 writes "true"/"false", 2.8 the RDPDiskDrives enum; both are read.
    pub fn redirect_disk_drives(&self, n: NodeId) -> bool {
        matches!(
            self.resolved(n, "RedirectDiskDrives", "InheritRedirectDiskDrives").unwrap_or("false"),
            "true" | "All" | "Local" | "Custom"
        )
    }

    pub fn redirect_disk_drives_custom(&self, n: NodeId) -> &str {
        self.resolved(n, "RedirectDiskDrivesCustom", "InheritRedirectDiskDrivesCustom").unwrap_or("")
    }

    /// Whether this connection asks for its desktop to be kept awake, through the folders
    /// while it inherits the answer. `None`: it does not say, so the preference decides.
    /// Anything but "true" or "false" is not an answer either.
    pub fn rdp_keep_awake(&self, n: NodeId) -> Option<bool> {
        match self.resolved(n, KEEP_AWAKE_ATTRIBUTE, INHERIT_KEEP_AWAKE_ATTRIBUTE)? {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        }
    }

    /// The keyboard layout this connection asks for, through the folders while it inherits it:
    /// the attribute as written, which `ony_rdp::keys::LayoutChoice` reads. `None`: it does not
    /// say, so Settings decides.
    pub fn rdp_keyboard_layout(&self, n: NodeId) -> Option<&str> {
        self.resolved(n, KEYBOARD_LAYOUT_ATTRIBUTE, INHERIT_KEYBOARD_LAYOUT_ATTRIBUTE)
            .map(str::trim)
            .filter(|v| !v.is_empty())
    }

    /// Whether this connection's terminal tabs make no sound, through the folders while it
    /// inherits the answer: `OnyTermSound` is "off".
    pub fn term_sound_off(&self, n: NodeId) -> bool {
        self.resolved(n, TERM_SOUND_ATTRIBUTE, INHERIT_TERM_SOUND_ATTRIBUTE) == Some("off")
    }

    /// A database connection's database, through the folders while it inherits it.
    pub fn db_name(&self, n: NodeId) -> &str {
        self.resolved(n, DB_NAME_ATTRIBUTE, INHERIT_DB_NAME_ATTRIBUTE).unwrap_or("").trim()
    }

    /// `require`, `prefer` or `off`. Anything else, or nothing, reads as `require`, but for
    /// Oracle as `prefer`: most Oracle servers listen without TLS, and Oracle's sign-in never
    /// sends the password in the clear.
    pub fn db_tls(&self, n: NodeId) -> &str {
        match self.resolved(n, DB_TLS_ATTRIBUTE, INHERIT_DB_TLS_ATTRIBUTE) {
            Some(v @ ("require" | "prefer" | "off")) => v,
            _ if self.protocol_type(n) == "Oracle" => "prefer",
            _ => "require",
        }
    }

    pub fn db_trust_cert(&self, n: NodeId) -> bool {
        self.resolved(n, DB_TRUST_CERT_ATTRIBUTE, INHERIT_DB_TRUST_CERT_ATTRIBUTE) == Some("true")
    }

    /// What [`DB_CERTIFICATE_ATTRIBUTE`] holds for this connection itself, trimmed, or "".
    pub fn db_certificate(&self, n: NodeId) -> &str {
        self.get(n).and_then(|x| x.attr(DB_CERTIFICATE_ATTRIBUTE)).unwrap_or("").trim()
    }

    /// An SMB connection's share to start in, through the folders while it inherits it.
    pub fn smb_share(&self, n: NodeId) -> &str {
        self.resolved(n, SMB_SHARE_ATTRIBUTE, INHERIT_SMB_SHARE_ATTRIBUTE).unwrap_or("").trim()
    }

    pub fn smb_folder(&self, n: NodeId) -> &str {
        self.resolved(n, SMB_FOLDER_ATTRIBUTE, INHERIT_SMB_FOLDER_ATTRIBUTE).unwrap_or("").trim()
    }

    /// `require`, `prefer` or `off`; anything else, or nothing, reads as `require`.
    pub fn smb_encrypt(&self, n: NodeId) -> &str {
        match self.resolved(n, SMB_ENCRYPT_ATTRIBUTE, INHERIT_SMB_ENCRYPT_ATTRIBUTE) {
            Some(v @ ("require" | "prefer" | "off")) => v,
            _ => "require",
        }
    }

    pub fn db_read_only(&self, n: NodeId) -> bool {
        self.resolved(n, DB_READ_ONLY_ATTRIBUTE, INHERIT_DB_READ_ONLY_ATTRIBUTE) == Some("true")
    }

    /// What [`DB_QUERIES_ATTRIBUTE`] holds for this connection itself, or "".
    pub fn db_queries(&self, n: NodeId) -> &str {
        self.get(n).and_then(|x| x.attr(DB_QUERIES_ATTRIBUTE)).unwrap_or("")
    }

    pub fn rdp_authentication_level(&self, n: NodeId) -> &str {
        self.resolved(n, "RDPAuthenticationLevel", "InheritRDPAuthenticationLevel").unwrap_or("NoAuth")
    }

    pub fn redirect_sound(&self, n: NodeId) -> &str {
        self.resolved(n, "RedirectSound", "InheritRedirectSound").unwrap_or("DoNotPlay")
    }

    pub fn resolution(&self, n: NodeId) -> &str {
        self.resolved(n, "Resolution", "InheritResolution").unwrap_or("FitToWindow")
    }

    pub fn automatic_resize(&self, n: NodeId) -> bool {
        self.resolved(n, "AutomaticResize", "InheritAutomaticResize").unwrap_or("true") != "false"
    }

    /// mRemoteNG's `Colors` (Colors256, Colors15Bit, Colors16Bit, Colors24Bit, Colors32Bit);
    /// its default is Colors16Bit.
    pub fn rdp_colors(&self, n: NodeId) -> &str {
        self.resolved(n, "Colors", "InheritColors").unwrap_or("Colors16Bit")
    }

    /// One of mRemoteNG's visual switches (`CacheBitmaps`, `DisplayWallpaper`,
    /// `DisplayThemes`, `EnableFontSmoothing`, `EnableDesktopComposition`), through the folders
    /// while it inherits it. Off unless it says "true", as mRemoteNG's defaults are.
    pub fn rdp_switch(&self, n: NodeId, key: &str) -> bool {
        let flag = format!("Inherit{key}");
        self.resolved(n, key, &flag).is_some_and(|v| v.trim().eq_ignore_ascii_case("true"))
    }

    /// `RedirectClipboard`: shared unless it says "false". Files from before the attribute
    /// have none, and their sessions always shared the clipboard.
    pub fn redirect_clipboard(&self, n: NodeId) -> bool {
        !self
            .resolved(n, "RedirectClipboard", "InheritRedirectClipboard")
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("false"))
    }

    pub fn gateway_usage_method(&self, n: NodeId) -> &str {
        self.resolved(n, "RDGatewayUsageMethod", "InheritRDGatewayUsageMethod").unwrap_or("Never")
    }

    pub fn gateway_hostname(&self, n: NodeId) -> &str {
        self.resolved(n, "RDGatewayHostname", "InheritRDGatewayHostname").unwrap_or("").trim()
    }

    pub fn gateway_use_connection_credentials(&self, n: NodeId) -> &str {
        self.resolved(n, "RDGatewayUseConnectionCredentials", "InheritRDGatewayUseConnectionCredentials")
            .unwrap_or("Yes")
    }

    pub fn gateway_username(&self, n: NodeId) -> &str {
        self.resolved(n, "RDGatewayUsername", "InheritRDGatewayUsername").unwrap_or("")
    }

    pub fn gateway_domain(&self, n: NodeId) -> &str {
        self.resolved(n, "RDGatewayDomain", "InheritRDGatewayDomain").unwrap_or("")
    }

    pub fn gateway_encrypted_password(&self, n: NodeId) -> &str {
        self.resolved(n, "RDGatewayPassword", "InheritRDGatewayPassword").unwrap_or("")
    }

    pub fn descr(&self, n: NodeId) -> &str {
        self.resolved(n, "Descr", "InheritDescription").unwrap_or("")
    }

    pub fn icon(&self, n: NodeId) -> &str {
        self.resolved(n, "Icon", "InheritIcon").unwrap_or("mRemoteNG")
    }

    /// The icon's colour, `#RRGGBB`, through the folders while the node inherits it. None:
    /// the theme's text colour, also for a value that is not a colour.
    pub fn icon_color(&self, n: NodeId) -> Option<String> {
        self.resolved(n, ICON_COLOR_ATTRIBUTE, INHERIT_ICON_COLOR_ATTRIBUTE).and_then(normalize_color)
    }

    pub fn panel(&self, n: NodeId) -> &str {
        self.resolved(n, "Panel", "InheritPanel").unwrap_or("")
    }

    pub fn expanded(&self, n: NodeId) -> bool {
        self.get(n).and_then(|x| x.attr("Expanded")) == Some("true")
    }

    pub fn external_app(&self, n: NodeId) -> &str {
        self.resolved(n, "ExtApp", "InheritExtApp").unwrap_or("")
    }

    /// Id of the jump-host connection, or "" for a direct one. Not inheritable on purpose:
    /// an inherited bastion would quietly route machines already inside the network.
    pub fn jump_connection_id(&self, n: NodeId) -> &str {
        self.get(n).and_then(|x| x.attr(JUMP_CONNECTION_ATTRIBUTE)).unwrap_or("")
    }

    /// The hops for `ssh -J`, outermost first. Stops at an Id that names nothing, at a
    /// folder, and at anything already visited, so a cycle cannot hang.
    pub fn jump_chain(&self, n: NodeId) -> Vec<NodeId> {
        let mut chain = Vec::new();
        let mut seen = vec![self.get(n).map(|x| x.id.clone()).unwrap_or_default()];
        let mut next = self.jump_connection_id(n).to_owned();
        while !next.is_empty() && !seen.contains(&next) {
            let Some(hop) = self.find_by_id(&next) else { break };
            if self.get(hop).is_none_or(Node::is_container) {
                break;
            }
            chain.push(hop);
            seen.push(next);
            next = self.jump_connection_id(hop).to_owned();
        }
        chain.reverse();
        chain
    }
}

/// The port a protocol uses when none is set; 0 for one without a port of its own.
pub fn default_port(protocol: &str) -> i64 {
    match protocol {
        "SSH1" | "SSH2" => 22,
        "Telnet" => 23,
        "RDP" => 3389,
        "VNC" => 5900,
        "HTTP" => 80,
        "HTTPS" => 443,
        "Rlogin" => 513,
        "SQLServer" => 1433,
        "PostgreSQL" => 5432,
        "Oracle" => 1521,
        "MySQL" => 3306,
        "SMB" => 445,
        _ => 0,
    }
}

/// An integer the way Swift's `Int(String)` reads one: an optional sign, then ASCII digits.
pub(crate) fn swift_int(text: &str) -> Option<i64> {
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// A fresh lowercase UUID, the form mRemoteNG writes Ids in.
pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

// MARK: new nodes, with mRemoteNG's default attributes

fn default_port_string(protocol: &str) -> &'static str {
    match protocol {
        "SSH1" | "SSH2" => "22",
        "Telnet" => "23",
        "VNC" => "5900",
        "HTTP" => "80",
        "HTTPS" => "443",
        "IntApp" | "SQLite" => "0",
        "SQLServer" => "1433",
        "PostgreSQL" => "5432",
        "Oracle" => "1521",
        "MySQL" => "3306",
        "SMB" => "445",
        _ => "3389",
    }
}

const DEFAULTS: &[(&str, &str)] = &[
    ("Descr", ""),
    ("Icon", "mRemoteNG"),
    ("Panel", "General"),
    ("Username", ""),
    ("Domain", ""),
    ("Password", ""),
    ("Hostname", ""),
    ("Protocol", "RDP"),
    ("PuttySession", "Default Settings"),
    ("Port", "3389"),
    ("ConnectToConsole", "false"),
    ("UseCredSsp", "true"),
    ("RenderingEngine", "IE"),
    ("ICAEncryptionStrength", "EncrBasic"),
    ("RDPAuthenticationLevel", "NoAuth"),
    ("RDPMinutesToIdleTimeout", "0"),
    ("RDPAlertIdleTimeout", "false"),
    ("LoadBalanceInfo", ""),
    ("Colors", "Colors16Bit"),
    ("Resolution", "FitToWindow"),
    ("AutomaticResize", "true"),
    ("DisplayWallpaper", "false"),
    ("DisplayThemes", "false"),
    ("EnableFontSmoothing", "false"),
    ("EnableDesktopComposition", "false"),
    ("CacheBitmaps", "false"),
    ("RedirectDiskDrives", "false"),
    ("RedirectPorts", "false"),
    ("RedirectPrinters", "false"),
    ("RedirectSmartCards", "false"),
    ("RedirectSound", "DoNotPlay"),
    ("SoundQuality", "Dynamic"),
    ("RedirectKeys", "false"),
    ("Connected", "false"),
    ("PreExtApp", ""),
    ("PostExtApp", ""),
    ("MacAddress", ""),
    ("UserField", ""),
    ("ExtApp", ""),
    ("VNCCompression", "CompNone"),
    ("VNCEncoding", "EncHextile"),
    ("VNCAuthMode", "AuthVNC"),
    ("VNCProxyType", "ProxyNone"),
    ("VNCProxyIP", ""),
    ("VNCProxyPort", "0"),
    ("VNCProxyUsername", ""),
    ("VNCProxyPassword", ""),
    ("VNCColors", "ColNormal"),
    ("VNCSmartSizeMode", "SmartSAspect"),
    ("VNCViewOnly", "false"),
    ("RDGatewayUsageMethod", "Never"),
    ("RDGatewayHostname", ""),
    ("RDGatewayUseConnectionCredentials", "Yes"),
    ("RDGatewayUsername", ""),
    ("RDGatewayPassword", ""),
    ("RDGatewayDomain", ""),
];

const INHERIT_FLAGS: &[&str] = &[
    "InheritCacheBitmaps",
    "InheritColors",
    "InheritDescription",
    "InheritDisplayThemes",
    "InheritDisplayWallpaper",
    "InheritEnableFontSmoothing",
    "InheritEnableDesktopComposition",
    "InheritDomain",
    "InheritIcon",
    "InheritPanel",
    "InheritPassword",
    "InheritPort",
    "InheritProtocol",
    "InheritPuttySession",
    "InheritRedirectDiskDrives",
    "InheritRedirectKeys",
    "InheritRedirectPorts",
    "InheritRedirectPrinters",
    "InheritRedirectSmartCards",
    "InheritRedirectSound",
    "InheritSoundQuality",
    "InheritResolution",
    "InheritAutomaticResize",
    "InheritUseConsoleSession",
    "InheritUseCredSsp",
    "InheritRenderingEngine",
    "InheritUsername",
    "InheritICAEncryptionStrength",
    "InheritRDPAuthenticationLevel",
    "InheritRDPMinutesToIdleTimeout",
    "InheritRDPAlertIdleTimeout",
    "InheritLoadBalanceInfo",
    "InheritPreExtApp",
    "InheritPostExtApp",
    "InheritMacAddress",
    "InheritUserField",
    "InheritExtApp",
    "InheritVNCCompression",
    "InheritVNCEncoding",
    "InheritVNCAuthMode",
    "InheritVNCProxyType",
    "InheritVNCProxyIP",
    "InheritVNCProxyPort",
    "InheritVNCProxyUsername",
    "InheritVNCProxyPassword",
    "InheritVNCColors",
    "InheritVNCSmartSizeMode",
    "InheritVNCViewOnly",
    "InheritRDGatewayUsageMethod",
    "InheritRDGatewayHostname",
    "InheritRDGatewayUseConnectionCredentials",
    "InheritRDGatewayUsername",
    "InheritRDGatewayPassword",
    "InheritRDGatewayDomain",
];

fn default_attributes(container: bool) -> BTreeMap<String, String> {
    let mut a: BTreeMap<String, String> = DEFAULTS.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
    a.insert("Type".into(), if container { "Container" } else { "Connection" }.into());
    a.insert("Expanded".into(), if container { "true" } else { "false" }.into());
    for k in INHERIT_FLAGS {
        a.insert((*k).to_owned(), "false".into());
    }
    a
}

/// A new connection with the attributes mRemoteNG gives one.
pub fn make_connection(name: &str, protocol: &str, hostname: &str) -> Node {
    let mut a = default_attributes(false);
    a.insert("Protocol".into(), protocol.into());
    a.insert("Hostname".into(), hostname.into());
    a.insert("Port".into(), default_port_string(protocol).into());
    Node::new(new_id(), name, false, a)
}

/// A new folder with the attributes mRemoteNG gives one.
pub fn make_container(name: &str) -> Node {
    Node::new(new_id(), name, true, default_attributes(true))
}
