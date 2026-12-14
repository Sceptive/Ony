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

/// The command line with the macros replaced, each value quoted. The template is read once,
/// so a value that itself looks like a macro (a name with `%Password%` in it) stays as it is.
pub fn substitute(template: &str, m: &Macros) -> String {
    // On Windows delayed expansion (cmd /V:ON, see `command`): it happens after cmd has parsed
    // the line, so a `"` or `&` in the password stays in the password. %ONY_PASSWORD% is
    // expanded before, and a password with a quote in it would end the quoting.
    let password = if cfg!(windows) { format!("\"!{PASSWORD_ENV}!\"") } else { format!("\"${PASSWORD_ENV}\"") };
    let values = [
        ("%Host%", shell_quoted(&m.host)),
        ("%Hostname%", shell_quoted(&m.host)),
        ("%Username%", shell_quoted(&m.username)),
        ("%User%", shell_quoted(&m.username)),
        ("%Port%", shell_quoted(&m.port)),
        ("%Domain%", shell_quoted(&m.domain)),
        ("%Name%", shell_quoted(&m.name)),
        ("%Description%", shell_quoted(&m.description)),
        ("%Password%", password),
    ];
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    'scan: while let Some(at) = rest.find('%') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        for (name, value) in &values {
            if let Some(after) = tail.strip_prefix(name) {
                out.push_str(value);
                rest = after;
                continue 'scan;
            }
        }
        out.push('%');
        rest = &tail[1..];
    }
    out.push_str(rest);
    out
}

/// The tab's program: the command line through the shell, with the password in the
/// environment.
pub fn command(line: &str, password: &str) -> ony_term::Command {
    let env = vec![(PASSWORD_ENV.to_owned(), password.to_owned())];
    if cfg!(windows) {
        let comspec = std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".into());
        // The line as it is: cmd parses it itself. /V:ON for the password's `!…!`.
        ony_term::Command {
            program: comspec.into(),
            args: vec!["/V:ON".into(), "/C".into(), line.into()],
            env,
            working_directory: None,
            verbatim_args: true,
        }
    } else {
        ony_term::Command {
            program: "/bin/sh".into(),
            args: vec!["-lc".into(), line.into()],
            env,
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn macros() -> Macros {
        Macros {
            host: "db.example".into(),
            username: "o'brien".into(),
            port: "22".into(),
            name: "x; rm -rf ~ & del %Password%".into(),
            ..Default::default()
        }
    }

    #[test]
    fn macros_are_quoted_and_the_password_stays_out_of_the_line() {
        let line = substitute("ssh -p %Port% %Username%@%Hostname% # %Name% %Password%", &macros());
        let expected = if cfg!(windows) {
            // cmd's own characters are taken out of the values, and the password is read
            // after cmd has parsed the line.
            r#"ssh -p "22" "o'brien"@"db.example" # "x; rm -rf ~ & del Password" "!ONY_PASSWORD!""#
        } else {
            r#"ssh -p '22' 'o'\''brien'@'db.example' # 'x; rm -rf ~ & del %Password%' "$ONY_PASSWORD""#
        };
        assert_eq!(line, expected);
        // A macro Ony does not know, and the format-like %d, stay as written.
        assert_eq!(substitute("echo %Other% %d", &macros()), "echo %Other% %d");
    }

    /// The line through the real shell (cmd on Windows): the name and a password full of the
    /// shell's own characters arrive as text, and nothing in them runs.
    #[test]
    fn a_tool_line_runs_with_its_values_as_text() {
        use std::time::{Duration, Instant};
        let password = r#"a" & echo INJECTED & "b!c^d%e;$(x)'"#;
        let line = substitute("echo [%Name%] [%Password%]", &macros());
        let size = ony_term::Size { columns: 120, lines: 10, cell_width: 8, cell_height: 16 };
        let mut s = ony_term::Session::spawn(&command(&line, password), size, 0, std::sync::Arc::new(|| {})).unwrap();
        let start = Instant::now();
        while !s.notices().iter().any(|n| matches!(n, ony_term::Notice::Exited(_))) {
            assert!(start.elapsed() < Duration::from_secs(10), "the tool did not end: {}", s.screen().text());
            std::thread::sleep(Duration::from_millis(20));
        }
        let text = s.screen().text();
        assert!(text.contains(password), "the password as it is: {text}");
        assert!(text.contains("x; rm -rf ~ & del "), "the name as text: {text}");
        assert!(!text.lines().any(|l| l.trim() == "INJECTED"), "nothing in the password ran: {text}");
        // The line reached the shell as written: quoting it for the C runtime, which cmd does
        // not read, would have put a backslash before each quote.
        assert!(!text.contains('\\'), "the line as written: {text}");
    }
}
