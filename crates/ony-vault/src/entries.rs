// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The entries a connection can be tagged with, whichever manager they are in, and which of
//! them fit the connection.

/// An entry of a password manager, without its secrets: what a list of entries shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// What finds it again: a KeePass entry's uuid, a 1Password item's reference.
    pub id: String,
    pub title: String,
    pub username: String,
    pub url: String,
    /// Where it is, outermost first: a KeePass entry's groups, a 1Password item's account and
    /// vault.
    pub group: Vec<String>,
    pub tags: Vec<String>,
}

/// The host in a URL or address as people type them: `ssh://user@web-01:22/x` → `web-01`.
fn host_of(text: &str) -> String {
    let text = text.trim();
    let rest = text.split_once("://").map_or(text, |(_, r)| r);
    let rest = rest.split(['/', '?', '#']).next().unwrap_or("");
    let rest = rest.rsplit_once('@').map_or(rest, |(_, h)| h);
    let host = if let Some(v6) = rest.strip_prefix('[') {
        v6.split(']').next().unwrap_or("")
    } else if rest.matches(':').count() == 1 {
        rest.split(':').next().unwrap_or("")
    } else {
        rest
    };
    host.to_lowercase()
}

/// How well `entry` fits a connection called `name` to `host`: 0 for not at all. The entries a
/// list offers first, best first; it never decides for the person.
pub fn fit(entry: &Entry, name: &str, host: &str) -> u32 {
    let host = host_of(host);
    let name = name.trim().to_lowercase();
    let title = entry.title.trim().to_lowercase();
    let url_host = host_of(&entry.url);
    let short = |h: &str| h.split('.').next().unwrap_or("").to_owned();
    let mut score = 0;
    if !host.is_empty() {
        if url_host == host {
            score = score.max(100);
        } else if !url_host.is_empty() && short(&url_host) == short(&host) && host.parse::<std::net::IpAddr>().is_err()
        {
            score = score.max(80);
        }
        if title == host || (!title.is_empty() && title == short(&host)) {
            score = score.max(90);
        } else if host.len() >= 3 && title.contains(&host) {
            score = score.max(60);
        }
    }
    if !name.is_empty() {
        if title == name {
            score = score.max(95);
        } else if name.len() >= 3 && (title.contains(&name) || (title.len() >= 3 && name.contains(&title))) {
            score = score.max(50);
        }
    }
    score
}

/// Whether `entry` has every word of `query` in its title, user name, URL, groups or tags.
pub fn matches(entry: &Entry, query: &str) -> bool {
    let haystack = format!(
        "{}\n{}\n{}\n{}\n{}",
        entry.title,
        entry.username,
        entry.url,
        entry.group.join("\n"),
        entry.tags.join("\n")
    )
    .to_lowercase();
    query.to_lowercase().split_whitespace().all(|w| haystack.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(title: &str, url: &str) -> Entry {
        Entry {
            id: "0".repeat(32),
            title: title.into(),
            username: "ops".into(),
            url: url.into(),
            group: vec!["Servers".into()],
            tags: vec!["prod".into()],
        }
    }

    #[test]
    fn hosts_are_read_from_what_people_type() {
        for (text, host) in [
            ("ssh://root@Web-01.example.com:2222/x", "web-01.example.com"),
            ("https://grafana.example.com/login?x", "grafana.example.com"),
            ("web-01", "web-01"),
            ("10.0.0.5:3389", "10.0.0.5"),
            ("rdp://[fe80::1]:3389", "fe80::1"),
            ("fe80::1", "fe80::1"),
            ("", ""),
        ] {
            assert_eq!(host_of(text), host, "{text}");
        }
    }

    #[test]
    fn the_entries_that_fit_a_connection_come_first() {
        let host = "web-01.example.com";
        let by_url = fit(&entry("Whatever", "ssh://web-01.example.com"), "web", host);
        let by_name = fit(&entry("Web 01", ""), "Web 01", host);
        let by_short_host = fit(&entry("web-01", ""), "front", host);
        let by_short_url = fit(&entry("x", "https://web-01.other.lan"), "front", host);
        let partly = fit(&entry("Production web-01.example.com root", ""), "front", host);
        let none = fit(&entry("Mail", "https://mail.example.com"), "front", host);
        assert!(
            by_url > by_name && by_name > by_short_host && by_short_host > by_short_url,
            "{by_url} {by_name} {by_short_host} {by_short_url}"
        );
        assert!(by_short_url > partly && partly > 0);
        assert_eq!(none, 0);
        // Addresses are not shortened: 10.0.0.5 is not 10.1.1.1.
        assert_eq!(fit(&entry("x", "rdp://10.1.1.1"), "", "10.0.0.5"), 0);
    }

    #[test]
    fn a_search_finds_every_word_anywhere() {
        let e = entry("Web 01", "ssh://web-01");
        assert!(matches(&e, ""));
        assert!(matches(&e, "servers WEB"));
        assert!(matches(&e, "prod ops"));
        assert!(!matches(&e, "web mail"));
    }
}
