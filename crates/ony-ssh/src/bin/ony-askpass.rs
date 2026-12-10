// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The askpass client on its own, for the command line and the tests. The app does the same
//! from its own executable when started with `--askpass`.

fn main() {
    let args: Vec<String> = std::env::args().collect();
    std::process::exit(ony_ssh::askpass::client_main(&args));
}
