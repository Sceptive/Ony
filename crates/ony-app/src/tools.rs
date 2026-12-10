// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! External tools: a command line with `%Host%`-style macros, run in a terminal tab for a
//! connection. mRemoteNXT's `substituteMacros` and `runTool`.

use ony_core::{Document, NodeId};

/// One value as a single literal word for the shell, so a connection named `x; rm -rf ~`
/// stays a name: names come from files people hand around.
pub fn shell_quoted(value: &str) -> String {
    if cfg!(windows) {
        // cmd.exe has no quote that stops everything; the characters it acts on inside
        // double quotes are taken out.
        let clean: String = value.chars().filter(|c| !matches!(c, '"' | '%' | '^' | '!')).collect();
        format!("\"{clean}\"")
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

/// The values a tool's macros stand for.
#[derive(Clone, Debug, Default)]
pub struct Macros {
    pub host: String,
    pub username: String,
    pub port: String,
    pub domain: String,
    pub name: String,
    pub description: String,
}

impl Macros {
    /// A connection's values, with inheritance resolved.
    pub fn of(doc: &Document, node: NodeId) -> Macros {
        let c = doc.cons();
        Macros {
            host: c.hostname(node).to_owned(),
            username: c.username(node).to_owned(),
            port: c.port(node).to_string(),
            domain: c.domain(node).to_owned(),
            name: c.get(node).map(|n| n.name().to_owned()).unwrap_or_default(),
            description: c.descr(node).to_owned(),
        }
    }
}

/// The environment variable `%Password%` reads the password from: it never becomes text
/// on a command line, which other processes of the user can read.
pub const PASSWORD_ENV: &str = "ONY_PASSWORD";

/// The command line with the macros replaced, each value quoted.
pub fn substitute(template: &str, m: &Macros) -> String {
    let mut s = template.to_owned();
    for (k, v) in [
        ("%Host%", &m.host),
        ("%Hostname%", &m.host),
        ("%Username%", &m.username),
        ("%User%", &m.username),
        ("%Port%", &m.port),
        ("%Domain%", &m.domain),
        ("%Name%", &m.name),
        ("%Description%", &m.description),
    ] {
        s = s.replace(k, &shell_quoted(v));
    }
    let password = if cfg!(windows) { format!("\"%{PASSWORD_ENV}%\"") } else { format!("\"${PASSWORD_ENV}\"") };
    s.replace("%Password%", &password)
}

/// The tab's program: the command line through the shell, with the password in the
/// environment.
pub fn command(line: &str, password: &str) -> ony_term::Command {
    let env = vec![(PASSWORD_ENV.to_owned(), password.to_owned())];
    if cfg!(windows) {
        let comspec = std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".into());
        ony_term::Command {
            program: comspec.into(),
            args: vec!["/C".into(), line.into()],
            env,
            working_directory: None,
        }
    } else {
        ony_term::Command {
            program: "/bin/sh".into(),
            args: vec!["-lc".into(), line.into()],
            env,
            working_directory: None,
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn macros_are_quoted_and_the_password_stays_out_of_the_line() {
        let m = Macros {
            host: "db.example".into(),
            username: "o'brien".into(),
            port: "22".into(),
            name: "x; rm -rf ~".into(),
            ..Default::default()
        };
        assert_eq!(
            substitute("ssh -p %Port% %Username%@%Hostname% # %Name% %Password%", &m),
            "ssh -p '22' 'o'\\''brien'@'db.example' # 'x; rm -rf ~' \"$ONY_PASSWORD\""
        );
        // A macro Ony does not know, and the format-like %d, stay as written.
        assert_eq!(substitute("echo %Other% %d", &m), "echo %Other% %d");
    }
}
