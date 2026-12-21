// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! External tools: a command line with `%Host%`-style macros, run in a terminal tab for a
//! connection. mRemoteNXT's `substituteMacros` and `runTool`.

use ony_core::{Document, NodeId};

/// The values a tool's macros stand for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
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
            username: crate::vault::username(doc, node),
            port: c.port(node).to_string(),
            domain: c.domain(node).to_owned(),
            name: c.get(node).map(|n| n.name().to_owned()).unwrap_or_default(),
            description: c.descr(node).to_owned(),
        }
    }

    /// The environment the tool runs with: each value in a variable of its own.
    pub fn env(&self) -> Vec<(String, String)> {
        [
            ("ONY_HOST", &self.host),
            ("ONY_USERNAME", &self.username),
            ("ONY_PORT", &self.port),
            ("ONY_DOMAIN", &self.domain),
            ("ONY_NAME", &self.name),
            ("ONY_DESCRIPTION", &self.description),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.clone()))
        .collect()
    }
}

/// The environment variable `%Password%` reads the password from: it never becomes text
/// on a command line, which other processes of the user can read.
pub const PASSWORD_ENV: &str = "ONY_PASSWORD";

/// The macros, and the variable each one reads.
const MACROS: [(&str, &str); 9] = [
    ("%Host%", "ONY_HOST"),
    ("%Hostname%", "ONY_HOST"),
    ("%Username%", "ONY_USERNAME"),
    ("%User%", "ONY_USERNAME"),
    ("%Port%", "ONY_PORT"),
    ("%Domain%", "ONY_DOMAIN"),
    ("%Name%", "ONY_NAME"),
    ("%Description%", "ONY_DESCRIPTION"),
    ("%Password%", PASSWORD_ENV),
];

/// Where in the shell's quoting a macro stands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Quoting {
    None,
    Single,
    Double,
}

/// The command line with each macro replaced by a reference to its variable, written for the
/// quoting it stands in, so the shell reads the value as one piece of text, exactly as it is.
///
/// The values never become part of the line: names and hosts come from files people hand
/// around, and a value pasted into the line could close the template's own quotes (`echo
/// '%Name%'` with a name of `'; rm -rf ~ #`) and run what follows. A variable's value is never
/// read as shell syntax, whatever the quoting around it, so a template whose quoting this
/// reads wrong gets a wrong value at worst, never a command.
///
/// For `sh`: `"$ONY_HOST"` outside quotes, `${ONY_HOST}` inside `"…"`, and `'"$ONY_HOST"'`
/// inside `'…'` (the single quotes closed and opened again around it). For `cmd.exe`, with
/// delayed expansion (`/V:ON`, see [`command`]), which happens after cmd has parsed the line:
/// `"!ONY_HOST!"` outside quotes and `!ONY_HOST!` inside them.
///
/// The template is read once, so a value that itself looks like a macro stays as it is.
pub fn substitute(template: &str) -> String {
    substitute_for(template, cfg!(windows))
}

fn substitute_for(template: &str, windows: bool) -> String {
    let mut out = String::with_capacity(template.len() + 32);
    let mut quoting = Quoting::None;
    let mut chars = template.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if c == '%' {
            if let Some((name, var)) = MACROS.iter().find(|(name, _)| template[at..].starts_with(name)) {
                out.push_str(&reference(var, quoting, windows));
                // The rest of the macro's name.
                for _ in 1..name.chars().count() {
                    chars.next();
                }
                continue;
            }
        }
        out.push(c);
        match (c, quoting) {
            // A backslash keeps the next character from ending or starting a quote (sh only:
            // cmd has no such escape inside quotes, and `^` outside them escapes no quote).
            ('\\', Quoting::None | Quoting::Double) if !windows => {
                if let Some((_, next)) = chars.next() {
                    out.push(next);
                }
            }
            ('\'', Quoting::None) if !windows => quoting = Quoting::Single,
            ('\'', Quoting::Single) => quoting = Quoting::None,
            ('"', Quoting::None) => quoting = Quoting::Double,
            ('"', Quoting::Double) => quoting = Quoting::None,
            _ => {}
        }
    }
    out
}

fn reference(var: &str, quoting: Quoting, windows: bool) -> String {
    match (windows, quoting) {
        (true, Quoting::Double) => format!("!{var}!"),
        (true, _) => format!("\"!{var}!\""),
        (false, Quoting::None) => format!("\"${var}\""),
        (false, Quoting::Double) => format!("${{{var}}}"),
        (false, Quoting::Single) => format!("'\"${var}\"'"),
    }
}

/// The tab's program: the command line through the shell, with the connection's values and
/// its password in the environment.
pub fn command(line: &str, values: &Macros, password: &str) -> ony_term::Command {
    let mut env = values.env();
    env.push((PASSWORD_ENV.to_owned(), password.to_owned()));
    if cfg!(windows) {
        let comspec = std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".into());
        // The line as it is: cmd parses it itself. /V:ON for the values' `!…!`.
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
    fn macros_become_references_to_their_variables() {
        let line = substitute_for("ssh -p %Port% %Username%@%Hostname% # %Name% %Password%", false);
        assert_eq!(line, r#"ssh -p "$ONY_PORT" "$ONY_USERNAME"@"$ONY_HOST" # "$ONY_NAME" "$ONY_PASSWORD""#);
        // In the template's own quotes.
        assert_eq!(substitute_for(r#"echo '%Name%' "%Host%""#, false), r#"echo ''"$ONY_NAME"'' "${ONY_HOST}""#);
        // An escaped quote opens nothing.
        assert_eq!(substitute_for(r#"echo \'%Host%"#, false), r#"echo \'"$ONY_HOST""#);
        let windows = substitute_for(r#"putty %Host% -l "%Username%""#, true);
        assert_eq!(windows, r#"putty "!ONY_HOST!" -l "!ONY_USERNAME!""#);
        // A macro Ony does not know, and the format-like %d, stay as written.
        assert_eq!(substitute_for("echo %Other% %d", false), "echo %Other% %d");
        assert_eq!(macros().env().iter().find(|(k, _)| k == "ONY_USERNAME").map(|(_, v)| v.as_str()), Some("o'brien"));
    }

    /// Runs `template` through the real shell (cmd on Windows) with `values` and `password`,
    /// and returns the screen.
    fn run(template: &str, values: &Macros, password: &str) -> String {
        use std::time::{Duration, Instant};
        let line = substitute(template);
        let size = ony_term::Size { columns: 200, lines: 20, cell_width: 8, cell_height: 16 };
        let mut s =
            ony_term::Session::spawn(&command(&line, values, password), size, 0, std::sync::Arc::new(|| {})).unwrap();
        let start = Instant::now();
        while !s.notices().iter().any(|n| matches!(n, ony_term::Notice::Exited(_))) {
            assert!(start.elapsed() < Duration::from_secs(10), "the tool did not end: {}", s.screen().text());
            std::thread::sleep(Duration::from_millis(20));
        }
        s.screen().text()
    }

    /// The line through the real shell: the name and a password full of the shell's own
    /// characters arrive as text, and nothing in them runs.
    #[test]
    fn a_tool_line_runs_with_its_values_as_text() {
        let password = r#"a" & echo INJECTED & "b!c^d%e;$(x)'"#;
        let text = run("echo [%Name%] [%Password%]", &macros(), password);
        assert!(text.contains(password), "the password as it is: {text}");
        // cmd's echo prints the quotes around the reference too; sh takes them off.
        let name = if cfg!(windows) { r#"["x; rm -rf ~ & del %Password%"]"# } else { "[x; rm -rf ~ & del %Password%]" };
        assert!(text.contains(name), "the name as it is: {text}");
        assert!(!text.lines().any(|l| l.trim() == "INJECTED"), "nothing in the password ran: {text}");
        // The line reached the shell as written: quoting it for the C runtime, which cmd does
        // not read, would have put a backslash before each quote.
        assert!(!text.contains('\\'), "the line as written: {text}");
    }

    /// Templates that put the macros in quotes of their own, as many imported from mRemoteNG
    /// do: values written to close those quotes stay values.
    #[test]
    fn quotes_in_the_template_do_not_let_a_value_out() {
        let evil = Macros {
            name: "'; echo INJECTED-NAME #".into(),
            host: "$(echo INJECTED-HOST)`echo INJECTED-TICK`".into(),
            description: "\"; echo INJECTED-DESC; \"\r\necho INJECTED-LINE".into(),
            ..Default::default()
        };
        let template = if cfg!(windows) {
            r#"echo ["%Name%"] ["%Host%"] [%Description%]"#
        } else {
            r#"echo ['%Name%'] ["%Host%"] [%Description%]"#
        };
        let text = run(template, &evil, "");
        for mark in ["INJECTED-NAME", "INJECTED-HOST", "INJECTED-TICK", "INJECTED-DESC", "INJECTED-LINE"] {
            assert!(!text.lines().any(|l| l.trim() == mark), "{mark} ran: {text}");
        }
        assert!(text.contains("'; echo INJECTED-NAME #"), "the name as it is: {text}");
        assert!(text.contains("$(echo INJECTED-HOST)`echo INJECTED-TICK`"), "the host as it is: {text}");
    }
}
