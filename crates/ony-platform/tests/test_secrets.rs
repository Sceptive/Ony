// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The stand-in secret store of ONY_TEST_PROFILE. One test in its own binary, because it
//! sets the environment.

use ony_platform::secrets::{
    forget_key_passphrase, key_passphrase, master_password, set_enabled, set_key_passphrase, set_master_password,
    SecretError,
};

#[test]
fn test_profile_keeps_passwords_per_file_privately() {
    let profile = std::env::temp_dir().join(format!("ony-secrets-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&profile);
    std::env::set_var("ONY_TEST_PROFILE", &profile);
    set_enabled(true);
    let a = profile.join("a.xml");
    let b = profile.join("b.xml");

    assert_eq!(master_password(&a).unwrap(), None);
    set_master_password(&a, "first").unwrap();
    set_master_password(&b, "other").unwrap();
    set_master_password(&a, "second").unwrap();
    assert_eq!(master_password(&a).unwrap().as_deref(), Some("second"));
    assert_eq!(master_password(&b).unwrap().as_deref(), Some("other"));

    // A key's passphrase is kept apart from a file's master password at the same path.
    set_key_passphrase(&a, "phrase").unwrap();
    assert_eq!(key_passphrase(&a).unwrap().as_deref(), Some("phrase"));
    assert_eq!(master_password(&a).unwrap().as_deref(), Some("second"));
    forget_key_passphrase(&a).unwrap();
    assert_eq!(key_passphrase(&a).unwrap(), None);
    assert_eq!(master_password(&a).unwrap().as_deref(), Some("second"));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(profile.join("test-secrets")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    // Turned off: nothing is read, nothing is written, and what was kept stays.
    set_enabled(false);
    assert_eq!(master_password(&a).unwrap(), None);
    assert!(matches!(set_master_password(&a, "third"), Err(SecretError::Off)));
    assert!(matches!(set_key_passphrase(&a, "p"), Err(SecretError::Off)));
    forget_key_passphrase(&a).unwrap();
    set_enabled(true);
    assert_eq!(master_password(&a).unwrap().as_deref(), Some("second"));
    std::fs::remove_dir_all(&profile).unwrap();
}
