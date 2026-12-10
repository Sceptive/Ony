// SPDX-License-Identifier: GPL-2.0-or-later
// Ony. Ported from mRemoteNXT's mrngprobe, Copyright (c) 2026 Razvan Cremenescu.

//! `onyprobe <confCons.xml> [out.xml] [--plain] [--dump-resolved] [--protect]`
//!
//! Reads a file and, given a second path, writes it back through the raw serializer, so the
//! two can be compared, and so can Ony's output and mRemoteNXT's `mrngprobe` output for the
//! same file. `--plain` writes a file that was encrypted as a whole without that encryption,
//! for comparing two such files by content. The master password of a file encrypted as a
//! whole comes from ONY_PASSWORD, else mRemoteNG's built-in one.
//!
//! `--dump-resolved` prints, instead of the report, every node with the values Ony resolves
//! for it (inheritance, defaults, the jump chain), one tab-separated line each, in the form
//! mRemoteNXT's `mrngprobe --dump-resolved` prints them: the two must match (compatibility
//! C4). Passwords appear as SHA-256 hashes.
//!
//! `--protect` writes `out.xml` as the app does after "Protect this file": every secret
//! sealed again under the password in ONY_NEW_PASSWORD, which has to pass Ony's rules.
//!
//! A developer tool, not shipped: the app saves only through `Document::save`.

use std::collections::BTreeMap;
use std::process::ExitCode;

use ony_core::crypto::{self, DEFAULT_PASSWORD};
use ony_core::{parser, serializer, ConfCons};

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let plain = args.iter().any(|a| a == "--plain");
    let dump_resolved = args.iter().any(|a| a == "--dump-resolved");
    let protect = args.iter().any(|a| a == "--protect");
    args.retain(|a| a != "--plain" && a != "--dump-resolved" && a != "--protect");
    let Some(path) = args.first() else {
        eprintln!("Usage: onyprobe <path-to-confCons.xml> [serialized-output.xml] [--plain]");
        return ExitCode::from(1);
    };
    let password = std::env::var("ONY_PASSWORD").unwrap_or_else(|_| DEFAULT_PASSWORD.to_owned());
    if protect {
        let (Some(out), Ok(new)) = (args.get(1), std::env::var("ONY_NEW_PASSWORD")) else {
            eprintln!("--protect needs an output path and ONY_NEW_PASSWORD");
            return ExitCode::from(1);
        };
        return match protect_file(path, out, &password, &new) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                println!("Protect failed: {e}");
                ExitCode::from(1)
            }
        };
    }
    if dump_resolved {
        return match std::fs::read(path)
            .map_err(|e| e.to_string())
            .and_then(|d| parser::parse(&d, &password).map_err(|e| e.to_string()))
        {
            Ok(doc) => {
                dump(&doc, &password);
                ExitCode::SUCCESS
            }
            Err(e) => {
                println!("Parse error: {e}");
                ExitCode::from(1)
            }
        };
    }
    match run(path, args.get(1), &password, plain) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            println!("Parse error: {e}");
            ExitCode::from(1)
        }
    }
}

fn run(path: &str, out: Option<&String>, password: &str, plain: bool) -> Result<(), String> {
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut doc = parser::parse(&data, password).map_err(|e| e.to_string())?;
    if doc.repaired_duplicate_ids > 0 {
        println!(
            "Repaired on load: {} node(s) shared an Id with an earlier node and got a fresh one",
            doc.repaired_duplicate_ids
        );
    }
    if let Some(out) = out {
        if plain {
            doc.full_file_encryption = false;
        }
        let xml = serializer::serialize(&doc, password).map_err(|e| e.to_string())?;
        std::fs::write(out, xml).map_err(|e| e.to_string())?;
        println!("Serialized to {out}");
    }
    report(&doc, password, &data)
}

fn report(doc: &ConfCons, password: &str, original: &[u8]) -> Result<(), String> {
    println!(
        "=== confCons {} | {}/{} | KDF {} ===",
        doc.conf_version, doc.encryption_engine, doc.block_cipher_mode, doc.kdf_iterations
    );
    let all = doc.all_nodes();
    let connections: Vec<_> = all.iter().copied().filter(|n| !doc.get(*n).unwrap().is_container()).collect();
    println!(
        "Nodes: {} | folders: {} | connections: {} | roots: {}",
        all.len(),
        all.len() - connections.len(),
        connections.len(),
        doc.roots().len()
    );
    let mut by_protocol: BTreeMap<&str, usize> = BTreeMap::new();
    for c in &connections {
        *by_protocol.entry(doc.protocol_type(*c)).or_default() += 1;
    }
    let mut counts: Vec<_> = by_protocol.into_iter().collect();
    counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    println!("Protocols: {}", counts.iter().map(|(p, n)| format!("{p}={n}")).collect::<Vec<_>>().join(" "));

    let builtin = doc.accepts_master_password(DEFAULT_PASSWORD);
    println!(
        "Master password: {}",
        if builtin {
            "mRemoteNG's built-in one (Ony opens this file read-only)"
        } else if doc.accepts_master_password(password) {
            "the one given in ONY_PASSWORD"
        } else {
            "not known"
        }
    );
    let key = if builtin { DEFAULT_PASSWORD } else { password };
    let with_password: Vec<_> = connections.iter().filter(|c| !doc.encrypted_password(**c).is_empty()).collect();
    let opened = with_password
        .iter()
        .filter(|c| {
            let sealed = doc.encrypted_password(***c);
            if doc.uses_legacy_encryption() {
                crypto::legacy_decrypt(sealed, key).is_some()
            } else {
                crypto::decrypt(sealed, key, doc.kdf_iterations).is_some()
            }
        })
        .count();
    println!("Encrypted passwords: {} | successfully decrypted: {opened}", with_password.len());

    // Save without whole-file encryption, read back, compare: the same document must come
    // out the same way twice.
    let mut flat = doc.clone();
    flat.full_file_encryption = false;
    let first = serializer::serialize(&flat, password).map_err(|e| e.to_string())?;
    let again = parser::parse(first.as_bytes(), password).map_err(|e| e.to_string())?;
    let second = serializer::serialize(&again, password).map_err(|e| e.to_string())?;
    println!(
        "Serialize round-trip: nodes {} -> {} | {}",
        all.len(),
        again.all_nodes().len(),
        if first == second { "OK" } else { "DIFFERS" }
    );
    let unchanged = !doc.full_file_encryption && first.as_bytes() == original;
    println!(
        "Saved unchanged: {}",
        if unchanged { "byte-identical to the input" } else { "no (normalized by the save)" }
    );
    Ok(())
}

/// A value on one line: backslash, tab, line feed and carriage return escaped.
fn field(value: &str) -> String {
    value.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n").replace('\r', "\\r")
}

/// What the dump shows for a stored secret: empty, "?" when it does not open, else the
/// SHA-256 of its plain text, so a dump never shows a password.
fn secret(sealed: &str, doc: &ConfCons, key: &str) -> String {
    use sha2::{Digest, Sha256};
    if sealed.is_empty() {
        return String::new();
    }
    let plain = if doc.uses_legacy_encryption() {
        crypto::legacy_decrypt(sealed, key)
    } else {
        crypto::decrypt(sealed, key, doc.kdf_iterations)
    };
    match plain {
        Some(p) => Sha256::digest(p.as_bytes()).iter().map(|b| format!("{b:02x}")).collect(),
        None => "?".to_owned(),
    }
}

/// Every node and what Ony resolves for it, as `mrngprobe --dump-resolved` prints it.
fn dump(doc: &ConfCons, password: &str) {
    let builtin = doc.accepts_master_password(DEFAULT_PASSWORD);
    let given = doc.accepts_master_password(password);
    let key = if builtin { DEFAULT_PASSWORD } else { password };
    let state = if builtin {
        "builtin"
    } else if given {
        "given"
    } else {
        "unknown"
    };
    let header =
        [doc.conf_version.clone(), doc.kdf_iterations.to_string(), doc.full_file_encryption.to_string(), state.into()];
    println!("{}", header.iter().map(|v| field(v)).collect::<Vec<_>>().join("\t"));
    for n in doc.all_nodes() {
        let node = doc.get(n).expect("a node all_nodes lists");
        let chain: Vec<String> =
            doc.jump_chain(n).into_iter().filter_map(|h| doc.get(h).map(|h| h.id().to_owned())).collect();
        let values: Vec<String> = vec![
            node.id().to_owned(),
            node.attr("Name").unwrap_or("").to_owned(),
            node.is_container().to_string(),
            doc.protocol_type(n).to_owned(),
            doc.hostname(n).to_string(),
            doc.port(n).to_string(),
            doc.username(n).to_owned(),
            doc.domain(n).to_owned(),
            secret(doc.encrypted_password(n), doc, key),
            doc.putty_session(n).to_owned(),
            doc.redirect_disk_drives(n).to_string(),
            doc.redirect_disk_drives_custom(n).to_owned(),
            doc.rdp_authentication_level(n).to_owned(),
            doc.redirect_sound(n).to_owned(),
            doc.resolution(n).to_owned(),
            doc.automatic_resize(n).to_string(),
            doc.gateway_usage_method(n).to_owned(),
            doc.gateway_hostname(n).to_owned(),
            doc.gateway_use_connection_credentials(n).to_owned(),
            doc.gateway_username(n).to_owned(),
            doc.gateway_domain(n).to_owned(),
            secret(doc.gateway_encrypted_password(n), doc, key),
            doc.descr(n).to_owned(),
            doc.icon(n).to_owned(),
            doc.panel(n).to_owned(),
            doc.expanded(n).to_string(),
            doc.external_app(n).to_owned(),
            chain.join(","),
        ];
        println!("{}", values.iter().map(|v| field(v)).collect::<Vec<_>>().join("\t"));
    }
}

/// Opens `path` with `password` (or mRemoteNG's built-in one), seals it under `new` the way
/// the app's "Protect this file" does, and writes the result to `out`.
fn protect_file(path: &str, out: &str, password: &str, new: &str) -> Result<(), String> {
    use ony_core::document::{Document, Opened};
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut doc = match Document::open(&data, Some(password)).map_err(|e| e.to_string())? {
        Opened::Ready(doc) => doc,
        Opened::NeedsPassword(_) => return Err("the file's master password is not the one given".into()),
    };
    let unreadable = doc.protect_with_chosen(new).map_err(|e| e.to_string())?;
    if !unreadable.is_empty() {
        return Err(format!("{} secret(s) did not open and were emptied", unreadable.len()));
    }
    std::fs::write(out, doc.save().map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}
