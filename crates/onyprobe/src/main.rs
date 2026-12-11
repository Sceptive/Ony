// SPDX-License-Identifier: GPL-2.0-or-later
// Ony. Ported from mRemoteNXT's mrngprobe, Copyright (c) 2026 Razvan Cremenescu.

//! `onyprobe <confCons.xml>`
//!
//! Reads a file and reports what Ony makes of it: the schema, the nodes, and whether the
//! stored passwords open. The master password comes from ONY_PASSWORD, else mRemoteNG's
//! built-in one.
//!
//! A developer tool, not shipped. It only reads.

use std::collections::BTreeMap;
use std::process::ExitCode;

use ony_core::crypto::{self, DEFAULT_PASSWORD};
use ony_core::{parser, ConfCons};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(path) = args.first() else {
        eprintln!("Usage: onyprobe <path-to-confCons.xml>");
        return ExitCode::from(1);
    };
    let password = std::env::var("ONY_PASSWORD").unwrap_or_else(|_| DEFAULT_PASSWORD.to_owned());
    let doc = match std::fs::read(path)
        .map_err(|e| e.to_string())
        .and_then(|d| parser::parse(&d, &password).map_err(|e| e.to_string()))
    {
        Ok(doc) => doc,
        Err(e) => {
            println!("Parse error: {e}");
            return ExitCode::from(1);
        }
    };
    report(&doc, &password);
    ExitCode::SUCCESS
}

fn report(doc: &ConfCons, password: &str) {
    if doc.repaired_duplicate_ids > 0 {
        println!(
            "Repaired on load: {} node(s) shared an Id with an earlier node and got a fresh one",
            doc.repaired_duplicate_ids
        );
    }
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
}
