// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Host keys (README, Security). ssh runs with `StrictHostKeyChecking=ask`, so a
//! machine's first key is a question that reaches Ony through askpass ([`question`] reads it),
//! and a key that changed is refused, in OpenSSH's words, which [`changed`] reads from what the
//! session printed. [`forget`] takes the old key out of Ony's known_hosts, so the next
//! connection asks about the new one.

use std::path::Path;
use std::process::{Command, Stdio};

/// ssh's question about a key it has not seen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    /// As ssh names it: `example.com`, or `[example.com]:2222` for another port.
    pub host: String,
    /// `ED25519`, `ECDSA`, `RSA`.
    pub key_type: String,
    /// `SHA256:…`.
    pub fingerprint: String,
}

/// A refused connection because the machine's key is not the one known for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changed {
    pub host: String,
    pub key_type: String,
    /// The fingerprint of the key the machine offered now.
    pub fingerprint: String,
}

/// The fingerprint in a text: the first `SHA256:` or `MD5:` word, without a closing full stop.
fn fingerprint(text: &str) -> Option<String> {
    text.split_whitespace()
        .find(|w| w.starts_with("SHA256:") || w.starts_with("MD5:"))
        .map(|w| w.trim_end_matches('.').to_owned())
}

/// Reads OpenSSH's "The authenticity of host 'h (addr)' can't be established. ED25519 key
/// fingerprint is SHA256:…. Are you sure you want to continue connecting (yes/no/[fingerprint])?"
pub fn question(prompt: &str) -> Option<Question> {
    // A server's own question can be worded like this one; only ssh's counts.
    if matches!(crate::askpass::classify(prompt), crate::Prompt::Server { .. }) {
        return None;
    }
    let start = prompt.find("authenticity of host '")? + "authenticity of host '".len();
    let quoted = &prompt[start..start + prompt[start..].find('\'')?];
    let host = quoted.split(" (").next()?.trim().to_owned();
    let line = prompt.lines().find(|l| l.contains("key fingerprint is"))?;
    let key_type = line.split_whitespace().next()?.to_owned();
    Some(Question { host, key_type, fingerprint: fingerprint(line)? })
}

/// Reads OpenSSH's "REMOTE HOST IDENTIFICATION HAS CHANGED" warning, wherever it is in `text`.
pub fn changed(text: &str) -> Option<Changed> {
    if !text.contains("REMOTE HOST IDENTIFICATION HAS CHANGED") {
        return None;
    }
    // "The fingerprint for the ED25519 key sent by the remote host is" then the fingerprint,
    // on the next line or the same one.
    let at = text.find("The fingerprint for the ")?;
    let rest = &text[at + "The fingerprint for the ".len()..];
    let key_type = rest.split_whitespace().next()?.to_owned();
    let fingerprint = fingerprint(rest)?;
    let host = text
        .find("Host key for ")
        .and_then(|i| text[i + "Host key for ".len()..].split_whitespace().next())
        .map(str::to_owned)
        .unwrap_or_default();
    Some(Changed { host, key_type, fingerprint })
}

/// Removes every key known for `host` (as ssh names it) from `known_hosts`, with ssh-keygen,
/// which also finds hashed entries.
pub fn forget(known_hosts: &Path, host: &str) -> Result<(), String> {
    // A name from a file: nothing that ssh-keygen could take for an option.
    if host.is_empty() || host.starts_with('-') {
        return Err(format!("not a host name: {host}"));
    }
    let keygen = crate::exec::find("ssh-keygen").ok_or("ssh-keygen was not found")?;
    let mut command = Command::new(keygen);
    command.arg("-R").arg(host).arg("-f").arg(known_hosts).stdin(Stdio::null());
    let out = crate::exec::without_window(&mut command).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        // ssh-keygen keeps the old list as known_hosts.old; that is the key being forgotten.
        let _ = std::fs::remove_file(known_hosts.with_extension("old"));
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_first_contact_question() {
        let prompt = "The authenticity of host '[127.0.0.1]:2299 ([127.0.0.1]:2299)' can't be established.\n\
                      ED25519 key fingerprint is SHA256:ZDOC38LWyVcyFkQbEPcQOttWsmyrDzQpdBuPuG6teh8.\n\
                      This key is not known by any other names.\n\
                      Are you sure you want to continue connecting (yes/no/[fingerprint])? ";
        assert_eq!(
            question(prompt),
            Some(Question {
                host: "[127.0.0.1]:2299".into(),
                key_type: "ED25519".into(),
                fingerprint: "SHA256:ZDOC38LWyVcyFkQbEPcQOttWsmyrDzQpdBuPuG6teh8".into(),
            })
        );
        assert_eq!(question("Are you sure? (yes/no)").map(|q| q.host), None);
    }

    /// As OpenSSH 10.3 prints it.
    #[test]
    fn reads_the_changed_key_warning() {
        let text = "@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@\n\
            @    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @\n\
            @@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@\n\
            IT IS POSSIBLE THAT SOMEONE IS DOING SOMETHING NASTY!\n\
            Someone could be eavesdropping on you right now (man-in-the-middle attack)!\n\
            It is also possible that a host key has just been changed.\n\
            The fingerprint for the ED25519 key sent by the remote host is\n\
            SHA256:ZDOC38LWyVcyFkQbEPcQOttWsmyrDzQpdBuPuG6teh8.\n\
            Please contact your system administrator.\n\
            Add correct host key in /tmp/known_wrong to get rid of this message.\n\
            Offending ED25519 key in /tmp/known_wrong:1\n\
            Host key for [127.0.0.1]:2299 has changed and you have requested strict checking.\n\
            Host key verification failed.\n";
        assert_eq!(
            changed(text),
            Some(Changed {
                host: "[127.0.0.1]:2299".into(),
                key_type: "ED25519".into(),
                fingerprint: "SHA256:ZDOC38LWyVcyFkQbEPcQOttWsmyrDzQpdBuPuG6teh8".into(),
            })
        );
        assert_eq!(changed("Connection refused"), None);
        assert!(forget(Path::new("/nonexistent"), "-oProxyCommand=x").is_err());
    }
}
