// SPDX-License-Identifier: GPL-2.0-or-later
// Ony. Ported from mRemoteNXT's ConfConsSerializer.swift, Copyright (c) 2026 Razvan Cremenescu.

//! Writing `confCons.xml` the way mRemoteNG (and mRemoteNXT) writes it, byte for byte: the
//! attribute order of the schema the file has, unknown attributes after the known ones in
//! sorted order, from 2.7 on only the inheritance flags that are on, 4-space indentation.
//!
//! This is the raw writer. The app saves through `Document::save`, which adds Ony's rule that
//! a file is never written under mRemoteNG's default password.

use std::collections::{BTreeMap, HashSet};
use std::sync::OnceLock;

use crate::crypto::{self, DEFAULT_PASSWORD};
use crate::model::{ConfCons, NodeId};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SerializeError {
    /// Whole-file encryption failed: the iteration count is out of range or there was no
    /// randomness to be had.
    #[error("the file could not be encrypted")]
    EncryptionFailed,
    /// Asked to encrypt the whole file under mRemoteNG's default password, which Ony never does.
    #[error("Ony does not encrypt a file with mRemoteNG's default password")]
    DefaultPasswordRefused,
}

/// mRemoteNG 2.6's order (also the order for any schema not listed below).
const ORDER_26: &[&str] = &[
    "Name",
    "Type",
    "Expanded",
    "Descr",
    "Icon",
    "Panel",
    "Id",
    "Username",
    "Domain",
    "Password",
    "Hostname",
    "Protocol",
    "PuttySession",
    "Port",
    "ConnectToConsole",
    "UseCredSsp",
    "RenderingEngine",
    "ICAEncryptionStrength",
    "RDPAuthenticationLevel",
    "RDPMinutesToIdleTimeout",
    "RDPAlertIdleTimeout",
    "LoadBalanceInfo",
    "Colors",
    "Resolution",
    "AutomaticResize",
    "DisplayWallpaper",
    "DisplayThemes",
    "EnableFontSmoothing",
    "EnableDesktopComposition",
    "CacheBitmaps",
    "RedirectDiskDrives",
    "RedirectDiskDrivesCustom",
    "RedirectPorts",
    "RedirectPrinters",
    "RedirectSmartCards",
    "RedirectSound",
    "SoundQuality",
    "RedirectKeys",
    "Connected",
    "PreExtApp",
    "PostExtApp",
    "MacAddress",
    "UserField",
    "ExtApp",
    "VNCCompression",
    "VNCEncoding",
    "VNCAuthMode",
    "VNCProxyType",
    "VNCProxyIP",
    "VNCProxyPort",
    "VNCProxyUsername",
    "VNCProxyPassword",
    "VNCColors",
    "VNCSmartSizeMode",
    "VNCViewOnly",
    "RDGatewayUsageMethod",
    "RDGatewayHostname",
    "RDGatewayUseConnectionCredentials",
    "RDGatewayUsername",
    "RDGatewayPassword",
    "RDGatewayDomain",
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
    "InheritRedirectDiskDrivesCustom",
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

/// mRemoteNG 1.77's order (schema 2.7), from its XmlConnectionNodeSerializer27.
const ORDER_27: &[&str] = &[
    "Name",
    "VmId",
    "UseVmId",
    "UseEnhancedMode",
    "Type",
    "Expanded",
    "Descr",
    "Icon",
    "Panel",
    "Id",
    "Username",
    "Domain",
    "Password",
    "Hostname",
    "Protocol",
    "RdpVersion",
    "SSHTunnelConnectionName",
    "OpeningCommand",
    "SSHOptions",
    "PuttySession",
    "Port",
    "ConnectToConsole",
    "UseCredSsp",
    "RenderingEngine",
    "RDPAuthenticationLevel",
    "RDPMinutesToIdleTimeout",
    "RDPAlertIdleTimeout",
    "LoadBalanceInfo",
    "Colors",
    "Resolution",
    "AutomaticResize",
    "DisplayWallpaper",
    "DisplayThemes",
    "EnableFontSmoothing",
    "EnableDesktopComposition",
    "DisableFullWindowDrag",
    "DisableMenuAnimations",
    "DisableCursorShadow",
    "DisableCursorBlinking",
    "CacheBitmaps",
    "RedirectDiskDrives",
    "RedirectPorts",
    "RedirectPrinters",
    "RedirectClipboard",
    "RedirectSmartCards",
    "RedirectSound",
    "SoundQuality",
    "RedirectAudioCapture",
    "RedirectKeys",
    "Connected",
    "PreExtApp",
    "PostExtApp",
    "MacAddress",
    "UserField",
    "Favorite",
    "ExtApp",
    "StartProgram",
    "StartProgramWorkDir",
    "VNCCompression",
    "VNCEncoding",
    "VNCAuthMode",
    "VNCProxyType",
    "VNCProxyIP",
    "VNCProxyPort",
    "VNCProxyUsername",
    "VNCProxyPassword",
    "VNCColors",
    "VNCSmartSizeMode",
    "VNCViewOnly",
    "RDGatewayUsageMethod",
    "RDGatewayHostname",
    "RDGatewayUseConnectionCredentials",
    "RDGatewayExternalCredentialProvider",
    "RDGatewayUserViaAPI",
    "RDGatewayUsername",
    "RDGatewayPassword",
    "RDGatewayDomain",
    "UseRCG",
    "UseRestrictedAdmin",
    "UserViaAPI",
    "EC2InstanceId",
    "EC2Region",
    "ExternalCredentialProvider",
    "ExternalAddressProvider",
    "InheritCacheBitmaps",
    "InheritColors",
    "InheritDescription",
    "InheritDisplayThemes",
    "InheritDisplayWallpaper",
    "InheritEnableFontSmoothing",
    "InheritEnableDesktopComposition",
    "InheritDisableFullWindowDrag",
    "InheritDisableMenuAnimations",
    "InheritDisableCursorShadow",
    "InheritDisableCursorBlinking",
    "InheritDomain",
    "InheritIcon",
    "InheritPanel",
    "InheritPassword",
    "InheritPort",
    "InheritProtocol",
    "InheritRdpVersion",
    "InheritSSHTunnelConnectionName",
    "InheritOpeningCommand",
    "InheritSSHOptions",
    "InheritPuttySession",
    "InheritRedirectDiskDrives",
    "InheritRedirectKeys",
    "InheritRedirectPorts",
    "InheritRedirectPrinters",
    "InheritRedirectClipboard",
    "InheritRedirectSmartCards",
    "InheritRedirectSound",
    "InheritSoundQuality",
    "InheritRedirectAudioCapture",
    "InheritResolution",
    "InheritAutomaticResize",
    "InheritUseConsoleSession",
    "InheritUseCredSsp",
    "InheritRenderingEngine",
    "InheritUsername",
    "InheritRDPAuthenticationLevel",
    "InheritRDPMinutesToIdleTimeout",
    "InheritRDPAlertIdleTimeout",
    "InheritLoadBalanceInfo",
    "InheritPreExtApp",
    "InheritPostExtApp",
    "InheritMacAddress",
    "InheritUserField",
    "InheritFavorite",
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
    "InheritRDGatewayExternalCredentialProvider",
    "InheritRDGatewayUserViaAPI",
    "InheritVmId",
    "InheritUseVmId",
    "InheritUseEnhancedMode",
    "InheritExternalCredentialProvider",
    "InheritUserViaAPI",
    "InheritUseRCG",
    "InheritUseRestrictedAdmin",
];

/// mRemoteNG 1.78's order (schema 2.8), from its XmlConnectionNodeSerializer28.
const ORDER_28: &[&str] = &[
    "Name",
    "VmId",
    "UseVmId",
    "UseEnhancedMode",
    "Type",
    "Expanded",
    "IsRootGroup",
    "Descr",
    "Icon",
    "Panel",
    "TabColor",
    "ConnectionFrameColor",
    "Id",
    "Username",
    "Domain",
    "Password",
    "Hostname",
    "Protocol",
    "RdpVersion",
    "SSHTunnelConnectionName",
    "OpeningCommand",
    "SSHOptions",
    "PuttySession",
    "Port",
    "ConnectToConsole",
    "UseCredSsp",
    "RenderingEngine",
    "RDPAuthenticationLevel",
    "RDPMinutesToIdleTimeout",
    "RDPAlertIdleTimeout",
    "LoadBalanceInfo",
    "Colors",
    "Resolution",
    "AutomaticResize",
    "DisplayWallpaper",
    "DisplayThemes",
    "EnableFontSmoothing",
    "EnableDesktopComposition",
    "DisableFullWindowDrag",
    "DisableMenuAnimations",
    "DisableCursorShadow",
    "DisableCursorBlinking",
    "CacheBitmaps",
    "RedirectDiskDrives",
    "RedirectDiskDrivesCustom",
    "RedirectPorts",
    "RedirectPrinters",
    "RedirectClipboard",
    "RedirectSmartCards",
    "RedirectSound",
    "SoundQuality",
    "RedirectAudioCapture",
    "RedirectKeys",
    "Connected",
    "PreExtApp",
    "PostExtApp",
    "MacAddress",
    "UserField",
    "EnvironmentTags",
    "Favorite",
    "ExtApp",
    "StartProgram",
    "StartProgramWorkDir",
    "VNCCompression",
    "VNCEncoding",
    "VNCAuthMode",
    "VNCProxyType",
    "VNCProxyIP",
    "VNCProxyPort",
    "VNCProxyUsername",
    "VNCProxyPassword",
    "VNCColors",
    "VNCSmartSizeMode",
    "VNCViewOnly",
    "RDGatewayUsageMethod",
    "RDGatewayHostname",
    "RDGatewayUseConnectionCredentials",
    "RDGatewayExternalCredentialProvider",
    "RDGatewayUserViaAPI",
    "RDGatewayUsername",
    "RDGatewayPassword",
    "RDGatewayAccessToken",
    "RDGatewayDomain",
    "UseRCG",
    "UseRestrictedAdmin",
    "UseRedirectionServerName",
    "UserViaAPI",
    "EC2InstanceId",
    "EC2Region",
    "ExternalCredentialProvider",
    "ExternalAddressProvider",
    "VaultOpenbaoMount",
    "VaultOpenbaoRole",
    "VaultOpenbaoSecretEngine",
    "InheritCacheBitmaps",
    "InheritColors",
    "InheritDescription",
    "InheritDisplayThemes",
    "InheritDisplayWallpaper",
    "InheritEnableFontSmoothing",
    "InheritEnableDesktopComposition",
    "InheritDisableFullWindowDrag",
    "InheritDisableMenuAnimations",
    "InheritDisableCursorShadow",
    "InheritDisableCursorBlinking",
    "InheritDomain",
    "InheritIcon",
    "InheritPanel",
    "InheritTabColor",
    "InheritConnectionFrameColor",
    "InheritPassword",
    "InheritPort",
    "InheritProtocol",
    "InheritRdpVersion",
    "InheritSSHTunnelConnectionName",
    "InheritOpeningCommand",
    "InheritSSHOptions",
    "InheritPuttySession",
    "InheritRedirectDiskDrives",
    "InheritRedirectDiskDrivesCustom",
    "InheritRedirectKeys",
    "InheritRedirectPorts",
    "InheritRedirectPrinters",
    "InheritRedirectClipboard",
    "InheritRedirectSmartCards",
    "InheritRedirectSound",
    "InheritSoundQuality",
    "InheritRedirectAudioCapture",
    "InheritResolution",
    "InheritAutomaticResize",
    "InheritUseConsoleSession",
    "InheritUseCredSsp",
    "InheritRenderingEngine",
    "InheritUsername",
    "InheritRDPAuthenticationLevel",
    "InheritRDPMinutesToIdleTimeout",
    "InheritRDPAlertIdleTimeout",
    "InheritLoadBalanceInfo",
    "InheritPreExtApp",
    "InheritPostExtApp",
    "InheritMacAddress",
    "InheritUserField",
    "InheritEnvironmentTags",
    "InheritFavorite",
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
    "InheritRDGatewayAccessToken",
    "InheritRDGatewayDomain",
    "InheritRDGatewayExternalCredentialProvider",
    "InheritRDGatewayUserViaAPI",
    "InheritVmId",
    "InheritUseVmId",
    "InheritUseEnhancedMode",
    "InheritExternalCredentialProvider",
    "InheritUserViaAPI",
    "InheritUseRCG",
    "InheritUseRestrictedAdmin",
    "InheritUseRedirectionServerName",
];

/// Schema 2.9: everything 2.8 writes, its own attributes after the 2.8 ones and its own
/// flags after the 2.8 flags.
fn order_29() -> &'static [&'static str] {
    static ORDER: OnceLock<Vec<&'static str>> = OnceLock::new();
    ORDER.get_or_init(|| {
        let first_flag = ORDER_28.iter().position(|k| k.starts_with("Inherit")).unwrap_or(ORDER_28.len());
        let mut v = ORDER_28[..first_flag].to_vec();
        v.extend(["TerminalBackend", "Color"]);
        v.extend_from_slice(&ORDER_28[first_flag..]);
        v.extend(["InheritTerminalBackend", "InheritColor"]);
        v
    })
}

struct Schema {
    order: &'static [&'static str],
    /// 2.6 writes every flag; 2.7 and later only the ones that are on.
    writes_off_inheritance: bool,
}

fn schema(version: &str) -> Schema {
    match version {
        "2.7" => Schema { order: ORDER_27, writes_off_inheritance: false },
        "2.8" => Schema { order: ORDER_28, writes_off_inheritance: false },
        "2.9" => Schema { order: order_29(), writes_off_inheritance: false },
        _ => Schema { order: ORDER_26, writes_off_inheritance: true },
    }
}

/// Writes a document. `password` encrypts the content when the document uses whole-file
/// encryption, and is unused otherwise.
pub fn serialize(doc: &ConfCons, password: &str) -> Result<String, SerializeError> {
    let version = if doc.conf_version.is_empty() { "2.6" } else { doc.conf_version.as_str() };
    let schema = schema(version);
    let mut body = String::new();
    for &root in doc.roots() {
        write_node(doc, root, 1, &schema, &mut body);
    }
    if doc.full_file_encryption {
        if password == DEFAULT_PASSWORD {
            return Err(SerializeError::DefaultPasswordRefused);
        }
        body = crypto::encrypt(&body, password, doc.kdf_iterations).ok_or(SerializeError::EncryptionFailed)?;
    }
    let mut s = String::with_capacity(body.len() + 512);
    s.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    s.push_str("<mrng:Connections xmlns:mrng=\"http://mremoteng.org\" Name=\"Connections\"");
    s.push_str(&format!(
        " Export=\"false\" EncryptionEngine=\"{}\" BlockCipherMode=\"{}\" KdfIterations=\"{}\"",
        escape(&doc.encryption_engine),
        escape(&doc.block_cipher_mode),
        doc.kdf_iterations
    ));
    s.push_str(&format!(
        " FullFileEncryption=\"{}\" Protected=\"{}\" ConfVersion=\"{}\">",
        if doc.full_file_encryption { "true" } else { "false" },
        escape(&doc.protected),
        escape(version)
    ));
    if !doc.full_file_encryption {
        s.push('\n');
    }
    s.push_str(&body);
    s.push_str("</mrng:Connections>");
    Ok(s)
}

fn write_node(doc: &ConfCons, id: NodeId, indent: usize, schema: &Schema, s: &mut String) {
    let Some(node) = doc.get(id) else { return };
    let pad = "    ".repeat(indent);
    s.push_str(&pad);
    s.push_str("<Node ");
    s.push_str(&attribute_string(&node.attributes, schema));
    if node.is_container() || node.plugin_data.is_some() {
        s.push_str(">\n");
        // mRemoteNG adds it with the attributes, before the children.
        if let Some(plugin) = &node.plugin_data {
            s.push_str(&format!("{pad}    <PluginData>{}</PluginData>\n", escape(plugin)));
        }
        for &child in doc.children(id) {
            write_node(doc, child, indent + 1, schema, s);
        }
        s.push_str(&pad);
        s.push_str("</Node>\n");
    } else {
        s.push_str(" />\n");
    }
}

fn attribute_string(all: &BTreeMap<String, String>, schema: &Schema) -> String {
    let skip = |k: &str, v: &str| !schema.writes_off_inheritance && k.starts_with("Inherit") && v != "true";
    let mut parts = Vec::with_capacity(all.len());
    let mut written = HashSet::new();
    for key in schema.order {
        if let Some(v) = all.get(*key) {
            if !skip(key, v) {
                parts.push(format!("{key}=\"{}\"", escape(v)));
            }
            written.insert(*key);
        }
    }
    // Attributes the schema does not know, sorted, at the end (a BTreeMap iterates sorted).
    for (k, v) in all {
        if !written.contains(k.as_str()) && !skip(k, v) {
            parts.push(format!("{k}=\"{}\"", escape(v)));
        }
    }
    parts.join(" ")
}

/// Escapes a value for XML. Characters XML 1.0 cannot hold at all, and U+FEFF, are left
/// out; CR, LF and TAB are written as character references, which a parser gives back as
/// they were (a raw one comes back as a space), and which is how .NET's XmlWriter writes them.
pub fn escape(v: &str) -> String {
    let mut r = String::with_capacity(v.len());
    for c in v.chars().filter(|c| is_kept(*c)) {
        match c {
            '&' => r.push_str("&amp;"),
            '<' => r.push_str("&lt;"),
            '>' => r.push_str("&gt;"),
            '"' => r.push_str("&quot;"),
            '\'' => r.push_str("&apos;"),
            '\r' => r.push_str("&#xD;"),
            '\n' => r.push_str("&#xA;"),
            '\t' => r.push_str("&#x9;"),
            c => r.push(c),
        }
    }
    r
}

/// The characters XML 1.0 allows (its Char production), U+FEFF aside.
fn is_kept(c: char) -> bool {
    matches!(c as u32, 0x9 | 0xA | 0xD | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10FFFF) && c != '\u{FEFF}'
}
