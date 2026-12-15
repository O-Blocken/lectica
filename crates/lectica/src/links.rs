//! Web addresses inside plain text (lesson notes, homework), so the views can show them as links.
//!
//! Recognised, each as one whitespace-separated word with its surrounding punctuation trimmed:
//! - `http://…` and `https://…`;
//! - `www.…` (opened over `https://`);
//! - a bare host with a path, such as `archives-en.example.com/collections/irish` (also opened
//!   over `https://`). The path is required, so prose like `f.eks.` or `kap. 11.2` never counts.
//!
//! Nothing else is a link: no `mailto:`, no other schemes, no addresses with `@`.

use std::ops::Range;

/// One address found in a text: its byte range there and the URL to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub range: Range<usize>,
    pub url: String,
}

/// Every web address in `text`, in order.
pub fn find(text: &str) -> Vec<Found> {
    let mut found = Vec::new();
    let mut start = None;
    for (index, ch) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        match (ch.is_whitespace(), start) {
            (false, None) => start = Some(index),
            (true, Some(from)) => {
                if let Some(link) = in_word(text, from, index) {
                    found.push(link);
                }
                start = None;
            }
            _ => {}
        }
    }
    found
}

/// The address in the word `text[from..to]`, if it is one.
fn in_word(text: &str, from: usize, to: usize) -> Option<Found> {
    let word = &text[from..to];
    let leading = word.len() - word.trim_start_matches(OPENERS).len();
    let mut core = &word[leading..];
    // Trailing punctuation belongs to the sentence, except a `)` the address itself opened
    // (`…/Irish_(language)`).
    while let Some(last) = core.chars().next_back() {
        let opened_here = last == ')' && core.matches('(').count() >= core.matches(')').count();
        if !CLOSERS.contains(&last) || opened_here {
            break;
        }
        core = &core[..core.len() - last.len_utf8()];
    }
    let url = url_for(core)?;
    let start = from + leading;
    Some(Found {
        range: start..start + core.len(),
        url,
    })
}

const OPENERS: &[char] = &['(', '[', '<', '"', '\'', '“', '‘', '«'];
const CLOSERS: &[char] = &[
    '.', ',', ';', ':', '!', '?', ')', ']', '>', '"', '\'', '”', '’', '»',
];

/// The URL a recognised word opens.
fn url_for(word: &str) -> Option<String> {
    if word.contains('@') {
        return None;
    }
    let lower = word.to_ascii_lowercase();
    for scheme in ["https://", "http://"] {
        if let Some(rest) = lower.strip_prefix(scheme) {
            return host_ok(rest.split(['/', '?', '#']).next()?).then(|| word.to_owned());
        }
    }
    if lower.contains("://") {
        return None;
    }
    let (host, path) = match word.split_once('/') {
        Some((host, path)) => (host, Some(path)),
        None => (word, None),
    };
    let www = host.to_ascii_lowercase().starts_with("www.");
    (host_ok(host) && (www || path.is_some())).then(|| format!("https://{word}"))
}

/// A host name of at least two labels whose last label (the top-level domain) is 2 to 24
/// letters; a port is allowed.
fn host_ok(host: &str) -> bool {
    let host = host.split_once(':').map_or(host, |(name, _)| name);
    let labels: Vec<&str> = host.split('.').collect();
    let Some((tld, rest)) = labels.split_last() else {
        return false;
    };
    !rest.is_empty()
        && (2..=24).contains(&tld.len())
        && tld.chars().all(|c| c.is_ascii_alphabetic())
        && rest.iter().all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
}

#[cfg(test)]
mod tests {
    use super::{Found, find};

    fn urls(text: &str) -> Vec<(&str, String)> {
        find(text)
            .into_iter()
            .map(|Found { range, url }| (&text[range], url))
            .collect()
    }

    #[test]
    fn schemes_www_and_bare_hosts_with_a_path_are_links() {
        assert_eq!(
            urls("Se https://example.org/bog/42 og www.example.dk i dag."),
            vec![
                (
                    "https://example.org/bog/42",
                    "https://example.org/bog/42".to_owned()
                ),
                ("www.example.dk", "https://www.example.dk".to_owned()),
            ]
        );
        assert_eq!(
            urls("Skim read this: archives-en.example.com/digitized-collections/irish (no videos)"),
            vec![(
                "archives-en.example.com/digitized-collections/irish",
                "https://archives-en.example.com/digitized-collections/irish".to_owned()
            )]
        );
        assert_eq!(
            urls("https://ktsdk.sharepoint.com/:b:/s/S2024Pro/IQAekt0X?e=xfgdlj"),
            vec![(
                "https://ktsdk.sharepoint.com/:b:/s/S2024Pro/IQAekt0X?e=xfgdlj",
                "https://ktsdk.sharepoint.com/:b:/s/S2024Pro/IQAekt0X?e=xfgdlj".to_owned()
            )]
        );
    }

    #[test]
    fn sentence_punctuation_stays_outside_the_link() {
        assert_eq!(
            urls("(se https://example.org/a)."),
            vec![("https://example.org/a", "https://example.org/a".to_owned())]
        );
        assert_eq!(
            urls("“https://example.org/b”, og så videre"),
            vec![("https://example.org/b", "https://example.org/b".to_owned())]
        );
        assert_eq!(
            urls("https://en.wikipedia.org/wiki/Irish_(language)."),
            vec![(
                "https://en.wikipedia.org/wiki/Irish_(language)",
                "https://en.wikipedia.org/wiki/Irish_(language)".to_owned()
            )],
            "a bracket the address opened is kept"
        );
    }

    #[test]
    fn prose_numbers_mail_and_other_schemes_are_not_links() {
        for text in [
            "f.eks. kapitel 11.1,2,3 og 3.g",
            "Læs side 112–118.",
            "mail lærer@example.dk",
            "javascript:alert(1) ftp://example.org/x",
            "example.dk alene",
            "https://",
            "a/b c.d/",
        ] {
            assert_eq!(urls(text), vec![], "{text}");
        }
    }

    #[test]
    fn ranges_are_byte_ranges_of_the_original_text() {
        let text = "Æblet: https://æ.example.dk/ø og mere";
        let found = find(text);
        assert_eq!(found.len(), 0, "a non-ASCII host is not recognised");
        let text = "Æble · https://example.dk/ø";
        let found = find(text);
        assert_eq!(&text[found[0].range.clone()], "https://example.dk/ø");
    }
}
