// SPDX-License-Identifier: GPL-2.0-or-later
// Ony. Ported from mRemoteNXT's MutationTests.swift, Copyright (c) 2026 Razvan Cremenescu.

//! Damaged copies of the fixtures, fed to the parser: bits flipped, bytes replaced, pieces
//! cut, copied or truncated, XML fragments inserted, values swapped for extreme ones. For
//! every input nothing may panic or take longer than `SLOWEST`; a file that opens has to
//! save, open again and save the same way; and Ony's rules must hold: a file opened with the
//! built-in password is read-only, and nothing Ony saves opens with it.
//!
//! Every run uses the same seed, so a failure repeats, unless ONY_FUZZ_SEED says otherwise
//! (`random`, or a number). ONY_FUZZ_ROUNDS sets how many inputs to try.

mod common;

use std::time::{Duration, Instant};

use base64::Engine;
use common::{fixture, fixture_names};
use ony_core::crypto::DEFAULT_PASSWORD;
use ony_core::{parser, serializer, ConfCons, Document, Opened, SaveError};

const SLOWEST: Duration = Duration::from_secs(2);
const FUZZ_PASSWORD: &str = "fuzz master password 1";

fn seed() -> u64 {
    let asked = std::env::var("ONY_FUZZ_SEED").unwrap_or_default();
    let seed = if asked == "random" {
        let mut b = [0u8; 8];
        getrandom::getrandom(&mut b).unwrap();
        u64::from_le_bytes(b) | 1
    } else {
        asked.parse().unwrap_or(20_261_206)
    };
    eprintln!("mutation: seed {seed}. ONY_FUZZ_SEED={seed} cargo test --test mutation repeats it.");
    seed
}

/// SplitMix64: a small generator whose sequence depends only on its seed.
struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `0..n`, n > 0.
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

const VALUES: &[&str] = &[
    "",
    "0",
    "-1",
    "1",
    "1000",
    "50000",
    "50001",
    "4294967296",
    "99999999999999999999",
    "true",
    "false",
    "NaN",
    "-0",
    "1e9",
    "2.6",
    "2.8",
    "9.9",
    "1.0",
    "0x10",
    " ",
    "\t",
    "&amp;",
    "&#10;",
    "&#0;",
    "%",
    "%Host%",
    "\\\\server\\share",
    "ä",
    "\u{1F600}",
    "RDP",
    "SSH2",
    "VNC",
    "Container",
    "Connection",
    "AES",
    "GCM",
    "Serpent",
    "CBC",
    "True",
    "False",
    "mR3m",
];

const FRAGMENTS: &[&str] = &[
    "<",
    ">",
    "&",
    "\"",
    "'",
    "=",
    "/>",
    "</Node>",
    "<Node ",
    "]]>",
    "<![CDATA[",
    "<!--",
    "-->",
    "<!DOCTYPE x [<!ENTITY a \"aaaaaaaaaa\">]>",
    "&a;",
    "&#xFFFF;",
    "&#x1;",
    "\u{0}",
    "\u{FEFF}",
    "\r\n",
    "\n",
    ":",
    ";",
    "\u{FFFD}",
    "<?xml version=\"1.0\"?>",
];

fn mutate(input: &[u8], rng: &mut SplitMix64) -> Vec<u8> {
    let mut b = input.to_vec();
    for _ in 0..1 + rng.below(4) {
        if b.is_empty() {
            b = b"<x/>".to_vec();
        }
        match rng.below(8) {
            0 => {
                let i = rng.below(b.len());
                b[i] ^= 1 << rng.below(8);
            }
            1 => {
                let i = rng.below(b.len());
                b[i] = rng.below(256) as u8;
            }
            2 => {
                let at = rng.below(b.len() + 1);
                let f = rng.pick(FRAGMENTS).as_bytes();
                b.splice(at..at, f.iter().copied());
            }
            3 => {
                let i = rng.below(b.len());
                let end = (i + 1 + rng.below(64)).min(b.len());
                b.drain(i..end);
            }
            4 => {
                let i = rng.below(b.len());
                let j = (i + 1 + rng.below(256)).min(b.len());
                let piece = b[i..j].to_vec();
                b.splice(j..j, piece);
            }
            5 => {
                let i = rng.below(b.len());
                b.truncate(i);
            }
            _ => {
                let starts: Vec<usize> = (1..b.len()).filter(|&i| b[i] == b'"' && b[i - 1] == b'=').collect();
                if starts.is_empty() {
                    continue;
                }
                let s = *rng.pick(&starts);
                let end = b[s + 1..].iter().position(|&c| c == b'"').map_or(b.len(), |p| s + 1 + p);
                let v = rng.pick(VALUES).as_bytes();
                b.splice(s + 1..end, v.iter().copied());
            }
        }
    }
    b
}

/// The document saved without whole-file encryption: the same document always gives the
/// same text, where an encrypted save differs by its random salt and nonce.
fn plain_text(doc: &ConfCons) -> Option<String> {
    let mut flat = doc.clone();
    flat.full_file_encryption = false;
    serializer::serialize(&flat, FUZZ_PASSWORD).ok()
}

fn check(input: &[u8]) -> Option<String> {
    // The raw format: opens, saves, opens again the same.
    if let Ok(opened) = parser::parse(input, DEFAULT_PASSWORD) {
        let _ = opened.accepts_master_password(DEFAULT_PASSWORD);
        let Ok(saved) = serializer::serialize(&opened, FUZZ_PASSWORD) else {
            if opened.full_file_encryption {
                return None; // an iteration count the encryption refuses; parsing already checked it
            }
            return Some("a file that opened did not save".into());
        };
        let again = match parser::parse(saved.as_bytes(), FUZZ_PASSWORD) {
            Ok(a) => a,
            Err(e) => return Some(format!("the saved file did not open again ({e})")),
        };
        if plain_text(&again) != plain_text(&opened) {
            return Some("the saved file opened as something else".into());
        }
    }
    // Ony's rules.
    if let Ok(Opened::Ready(mut doc)) = Document::open(input, None) {
        if doc.read_only().is_none() {
            return Some("a file opened without a password is editable".into());
        }
        match doc.save() {
            Err(SaveError::ReadOnly(_)) => {}
            other => return Some(format!("a read-only file saved: {other:?}")),
        }
        if let Ok((password, _)) = doc.protect_with_generated() {
            if let Ok(saved) = doc.save() {
                match Document::open(saved.as_bytes(), None) {
                    Ok(Opened::NeedsPassword(_)) => {}
                    Ok(Opened::Ready(_)) => return Some("a protected save opens with the built-in password".into()),
                    Err(e) => return Some(format!("a protected save did not open ({e})")),
                }
                if !matches!(Document::open(saved.as_bytes(), Some(&password)), Ok(Opened::Ready(_))) {
                    return Some("a protected save did not open with its new password".into());
                }
            }
        }
    }
    None
}

#[test]
fn damaged_connection_files() {
    let seed = seed();
    let mut rng = SplitMix64(seed ^ 0x9E37_79B9_7F4A_7C15);
    let seeds: Vec<Vec<u8>> = fixture_names().iter().map(|n| fixture(n)).collect();
    let rounds: usize = std::env::var("ONY_FUZZ_ROUNDS").ok().and_then(|r| r.parse().ok()).unwrap_or(3_000);
    for round in 0..rounds {
        let input = mutate(rng.pick(&seeds), &mut rng);
        let started = Instant::now();
        let mut problem = check(&input);
        let took = started.elapsed();
        if problem.is_none() && took > SLOWEST && !cfg!(debug_assertions) {
            problem = Some(format!("it took {:.1} s", took.as_secs_f64()));
        }
        if let Some(problem) = problem {
            panic!(
                "Round {round}, seed {seed}: {problem}. The input, in base64: {}",
                base64::engine::general_purpose::STANDARD.encode(&input)
            );
        }
    }
}
