// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

use std::collections::HashMap;
use std::path::PathBuf;

use ony_platform::paths::{places, Os, Places};

fn with(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<PathBuf> {
    let map: HashMap<String, PathBuf> = vars.iter().map(|(k, v)| (k.to_string(), PathBuf::from(v))).collect();
    move |k| map.get(k).cloned()
}

#[test]
fn linux_uses_xdg_and_falls_back_to_dot_config() {
    let p = places(Os::Other, with(&[("HOME", "/home/u")])).unwrap();
    assert_eq!(p, Places { config: "/home/u/.config/ony".into(), data: "/home/u/.local/share/ony".into() });
    assert_eq!(p.default_connections_file(), PathBuf::from("/home/u/.config/ony/connections.ony"));
    // mRemoteNG's file in the same folder, which Ony opens when it has none of its own.
    assert_eq!(p.legacy_connections_file(), PathBuf::from("/home/u/.config/ony/confCons.xml"));

    let p = places(Os::Other, with(&[("HOME", "/home/u"), ("XDG_CONFIG_HOME", "/cfg"), ("XDG_DATA_HOME", "/dat")]))
        .unwrap();
    assert_eq!(p, Places { config: "/cfg/ony".into(), data: "/dat/ony".into() });

    // A relative XDG value is invalid by the specification and ignored.
    let p = places(Os::Other, with(&[("HOME", "/home/u"), ("XDG_CONFIG_HOME", "rel")])).unwrap();
    assert_eq!(p.config, PathBuf::from("/home/u/.config/ony"));
}

#[test]
fn macos_uses_application_support() {
    let p = places(Os::MacOs, with(&[("HOME", "/Users/u")])).unwrap();
    assert_eq!(p.default_connections_file(), PathBuf::from("/Users/u/Library/Application Support/Ony/connections.ony"));
    assert_eq!(p.legacy_connections_file(), PathBuf::from("/Users/u/Library/Application Support/Ony/confCons.xml"));
}

#[test]
fn windows_uses_appdata() {
    let p = places(Os::Windows, with(&[("APPDATA", r"C:\Users\u\AppData\Roaming")])).unwrap();
    assert_eq!(p.config, PathBuf::from(r"C:\Users\u\AppData\Roaming").join("Ony"));
    let p = places(Os::Windows, with(&[("USERPROFILE", r"C:\Users\u")])).unwrap();
    assert_eq!(p.config, PathBuf::from(r"C:\Users\u").join("AppData").join("Roaming").join("Ony"));
}

#[test]
fn test_profile_wins_and_no_home_is_none() {
    let p = places(Os::MacOs, with(&[("HOME", "/Users/u"), ("ONY_TEST_PROFILE", "/t")])).unwrap();
    assert_eq!(p, Places { config: "/t/config".into(), data: "/t/data".into() });
    assert_eq!(places(Os::Other, with(&[])), None);
}

#[test]
fn new_private_file_never_replaces_one() {
    let dir = std::env::temp_dir().join(format!("ony-paths-{}", std::process::id()));
    ony_platform::paths::create_private_dir(&dir).unwrap();
    let f = dir.join("confCons.xml");
    ony_platform::paths::write_new_private_file(&f, b"one").unwrap();
    assert!(ony_platform::paths::write_new_private_file(&f, b"two").is_err());
    assert_eq!(std::fs::read(&f).unwrap(), b"one");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
