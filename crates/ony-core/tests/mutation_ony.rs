// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The same treatment `mutation.rs` gives `confCons.xml`, for `.ony`, in two legs.
//!
//! One: damaged XML fixtures, and for every input that still opens, the trip through `.ony` and
//! back has to give the same document. Two: damaged `.ony` text -- bits flipped, pieces cut,
//! indentation wrecked, YAML's own indicators injected -- where nothing may panic or take longer
//! than `SLOWEST`, and anything that opens has to save, open again and compare equal.
//!
//! A sibling of `mutation.rs` rather than more rounds inside it: that suite runs from a fixed
//! seed through a fixed table of operators, and the point of the fixed seed is that a seed means
//! a sequence. Adding to it would silently change every input it has ever tried.

mod common;

use std::time::{Duration, Instant};

use base64::Engine;
use common::{fixture, fixture_names, ony_fixture_names, same_document, SplitMix64};
use ony_core::crypto::DEFAULT_PASSWORD;
use ony_core::{ony_parser, ony_serializer, parser, ConfCons};

const SLOWEST: Duration = Duration::from_secs(2);
const PASSWORD: &str = "fuzz master password 1";

/// The pieces most likely to mean something to YAML, or to a reader of it.
const FRAGMENTS: &[&str] = &[
    "\t",
    "  ",
    "\n",
    "\r\n",
    "- ",
    "? ",
    ": ",
    " #",
    "---\n",
    "...\n",
    "&a ",
    "*a ",
    "!!str ",
    "[",
    "]",
    "{",
    "}",
    "\"",
    "'",
    "|",
    ">",
    "\u{0}",
    "\u{FEFF}",
    "\u{FFFD}",
    "ony: 2\n",
    "nodes:\n",
    "children:\n",
    "attributes:\n",
    "pluginData: x\n",
    "sealed: AAAA\n",
    "kdfIterations: 50001\n",
    "Id: same\n",
    "\\u",
    "0x",
    "@",
    "`",
];

/// Values a hand edit might put on the right of a colon.
const VALUES: &[&str] = &[
    "",
    " ",
    "~",
    "null",
    "true",
    "True",
    "50001",
    "-1",
    "99999999999999999999",
    "[]",
    "{}",
    "*a",
    "&a",
    "!!int 1",
    "\"unterminated",
    "'unterminated",
    "a: b",
    "#c",
    "\u{0}",
    "\u{FEFF}",
    "x",
];

fn mutate(input: &[u8], rng: &mut SplitMix64) -> Vec<u8> {
    let mut b = input.to_vec();
    for _ in 0..1 + rng.below(4) {
        if b.is_empty() {
            b = b"ony: 1\n".to_vec();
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
                b.truncate(i);
            }
            // Wreck one line's indentation, which is the whole of YAML's structure.
            5 => {
                let starts: Vec<usize> = (0..b.len()).filter(|&i| i == 0 || b[i - 1] == b'\n').collect();
                let at = *rng.pick(&starts);
                if rng.below(2) == 0 {
                    b.splice(at..at, std::iter::repeat_n(b' ', 1 + rng.below(6)));
                } else {
                    let end = (at..b.len()).find(|&i| b[i] != b' ').unwrap_or(b.len());
                    b.drain(at..end);
                }
            }
            // Replace a value, as a hand edit would.
            6 => {
                let colons: Vec<usize> =
                    (0..b.len().saturating_sub(1)).filter(|&i| b[i] == b':' && b[i + 1] == b' ').collect();
                if colons.is_empty() {
                    continue;
                }
                let c = *rng.pick(&colons);
                let end = b[c..].iter().position(|&x| x == b'\n').map_or(b.len(), |p| c + p);
                let v = rng.pick(VALUES).as_bytes();
                b.splice(c + 2..end, v.iter().copied());
            }
            // Copy a run, which can duplicate a key or half a node.
            _ => {
                let i = rng.below(b.len());
                let j = (i + 1 + rng.below(256)).min(b.len());
                let piece = b[i..j].to_vec();
                b.splice(j..j, piece);
            }
        }
    }
    b
}

/// The document saved plainly: a sealed save differs every time by its random salt and nonce.
fn plain_text(doc: &ConfCons) -> Option<String> {
    let mut flat = doc.clone();
    flat.full_file_encryption = false;
    ony_serializer::serialize(&flat, PASSWORD).ok()
}

/// A `.ony` file that opens has to save, open again, and be the same document and the same text.
fn check_ony(input: &[u8]) -> Option<String> {
    let Ok(opened) = ony_parser::parse(input, PASSWORD) else { return None };
    let Some(saved) = plain_text(&opened) else {
        return Some("a file that opened did not save".into());
    };
    let again = match ony_parser::parse(saved.as_bytes(), PASSWORD) {
        Ok(a) => a,
        Err(e) => return Some(format!("the saved file did not open again ({e})")),
    };
    let mut flat = opened.clone();
    flat.full_file_encryption = false;
    if let Err(why) = same_document(&flat, &again) {
        return Some(format!("the saved file opened as something else ({why})"));
    }
    if plain_text(&again).as_deref() != Some(saved.as_str()) {
        return Some("saving what was read gave different text".into());
    }
    None
}

/// A damaged `confCons.xml` that still opens has to survive the trip through `.ony`.
fn check_xml(input: &[u8]) -> Option<String> {
    let Ok(mut from_xml) = parser::parse(input, DEFAULT_PASSWORD) else { return None };
    // Sealing is random; the tree is what has to carry over.
    from_xml.full_file_encryption = false;
    let Some(text) = plain_text(&from_xml) else {
        return Some("a file that opened as XML did not save as .ony".into());
    };
    match ony_parser::parse(text.as_bytes(), PASSWORD) {
        Ok(back) => {
            same_document(&from_xml, &back).err().map(|why| format!("the trip through .ony changed it ({why})"))
        }
        Err(e) => Some(format!("Ony wrote a .ony file it cannot read ({e})")),
    }
}

fn run(suite: &str, seeds: &[Vec<u8>], check: fn(&[u8]) -> Option<String>, default_seed: u64) {
    let seed = common::fuzz_seed(suite, default_seed);
    let mut rng = SplitMix64(seed ^ 0x9E37_79B9_7F4A_7C15);
    let rounds: usize = std::env::var("ONY_FUZZ_ROUNDS").ok().and_then(|r| r.parse().ok()).unwrap_or(3_000);
    for round in 0..rounds {
        let input = mutate(rng.pick(seeds), &mut rng);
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

#[test]
fn damaged_ony_files() {
    let seeds: Vec<Vec<u8>> = ony_fixture_names().iter().map(|n| fixture(n)).collect();
    assert!(!seeds.is_empty(), "there are no .ony fixtures to damage");
    run("mutation_ony", &seeds, check_ony, 20_261_211);
}

#[test]
fn damaged_confcons_files_still_carry_over_to_ony() {
    let seeds: Vec<Vec<u8>> = fixture_names().iter().map(|n| fixture(n)).collect();
    run("mutation_ony_import", &seeds, check_xml, 20_261_212);
}
