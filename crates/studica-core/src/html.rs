//! HTML-to-plain-text conversion for Teams homework descriptions and Studica lesson notes.
//!
//! Teams sends a lesson's homework `description` as an HTML fragment, and a Studica session's
//! `description` (the lesson note) is HTML whenever the teacher used the rich-text editor. The
//! domain model (and with it the SQLite cache and every view) must only ever see readable text, so
//! the mapping boundaries in [`crate::teams_source`] and [`crate::studica_source`] convert here.
//!
//! The conversion is lossy by design and in one direction only: element markup, attributes and
//! the contents of `script`/`style` are dropped, block boundaries and `<br>` become line breaks,
//! list items get a `- ` bullet, character references are decoded and whitespace is collapsed.
//! Nothing is fetched, re-encoded as HTML or rendered; the output is plain text.
//!
//! The workspace's existing `html5gum` tokenizer handles malformed markup and the complete HTML
//! entity table without pulling in a browser or renderer.

use html5gum::{DefaultEmitter, Token, Tokenizer};

const MAX_HOMEWORK_HTML_BYTES: usize = 256 * 1024;
/// Longer link targets are dropped rather than kept as text.
const MAX_HREF_BYTES: usize = 2048;

/// Element types whose text content is never shown to the reader.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Dropped {
    Script,
    Style,
}

/// Readable text for a field that is sometimes an HTML fragment and sometimes plain text (a
/// Studica lesson's `description`): markup goes through [`to_plain_text`], anything else is only
/// trimmed, so the line breaks and blank lines a teacher typed survive. Idempotent: the result of
/// a converted fragment carries no markup, so a second pass only trims it.
pub fn note_text(value: &str) -> String {
    if looks_like_markup(value) {
        to_plain_text(value)
    } else {
        value.trim().to_owned()
    }
}

/// Whether `value` contains a tag (`<p>`, `</a>`, `<br/>`, `<!-- -->`) or a character reference
/// (`&amp;`, `&#39;`). A lone `<` or `&` in prose ("a < b", "R & D") is not markup.
fn looks_like_markup(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.iter().enumerate().any(|(index, &byte)| {
        let rest = &bytes[index + 1..];
        match byte {
            b'<' => {
                matches!(rest.first(), Some(b'a'..=b'z' | b'A'..=b'Z' | b'/' | b'!'))
                    && rest.contains(&b'>')
            }
            b'&' => {
                let name = rest
                    .iter()
                    .take(32)
                    .take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'#')
                    .count();
                name > 0 && rest.get(name) == Some(&b';')
            }
            _ => false,
        }
    })
}

/// Converts an HTML fragment into the plain text the domain model stores.
/// For oversized descriptions, converts the longest UTF-8 prefix within the byte limit.
pub fn to_plain_text(html: &str) -> String {
    let html = &html[..html.floor_char_boundary(MAX_HOMEWORK_HTML_BYTES)];
    let mut out = Writer::new(html.len());
    let mut emitter = DefaultEmitter::default();
    // Switch to script/raw-text states so their contents arrive as strings we can discard rather
    // than as markup that could leak into the visible text.
    emitter.naively_switch_states(true);
    let tokenizer = Tokenizer::new_with_emitter(html, emitter);
    let mut dropped: Option<Dropped> = None;
    // The open link's web address and where its wording starts in the output.
    let mut anchor: Option<(String, usize)> = None;
    for token in tokenizer.flatten() {
        match token {
            Token::StartTag(tag) => {
                if dropped.is_some() {
                    continue;
                }
                if let Some(kind) = dropped_element(&tag.name) {
                    // A trailing slash does not close an HTML script or style element.
                    dropped = Some(kind);
                    continue;
                }
                match tag.name.as_slice() {
                    b"a" => anchor = web_href(&tag).map(|href| (href, out.raw.len())),
                    b"br" => out.line_break(),
                    b"li" => out.list_item(),
                    name if is_block(name) => out.line_break(),
                    _ => {}
                }
            }
            Token::EndTag(tag) => {
                if let Some(kind) = dropped {
                    if kind.matches(&tag.name) {
                        dropped = None;
                    }
                    continue;
                }
                if tag.name.as_slice() == b"a"
                    && let Some((href, start)) = anchor.take()
                {
                    out.link_target(&href, start);
                }
                if is_block(&tag.name) {
                    out.end_block();
                }
            }
            Token::String(text) if dropped.is_none() => {
                out.text(&String::from_utf8_lossy(&text.value));
            }
            _ => {}
        }
    }
    out.finish()
}

/// A link's `href` when it is an `http:` or `https:` address: the only targets worth keeping in plain
/// text (a reader can open them), and never `javascript:`, `data:` or relative paths.
fn web_href<S: html5gum::SpanBound>(tag: &html5gum::StartTag<S>) -> Option<String> {
    let value = tag.attributes.get(b"href".as_slice())?;
    let href = std::str::from_utf8(&value.value).ok()?.trim();
    let lower = href.get(..8)?.to_ascii_lowercase();
    let web = lower.starts_with("https://") || lower.starts_with("http://");
    let clean =
        href.len() <= MAX_HREF_BYTES && !href.chars().any(|c| c.is_whitespace() || c.is_control());
    (web && clean).then(|| href.to_owned())
}

/// Accumulates the pieces so block breaks never leave blank lines or stray bullets behind: a
/// break only opens once the line carries visible text, and a list marker is owed to the next
/// visible piece instead of being written up front.
struct Writer {
    raw: String,
    bullet: bool,
    content: bool,
}

impl Writer {
    fn new(capacity: usize) -> Self {
        Self {
            raw: String::with_capacity(capacity),
            bullet: false,
            content: false,
        }
    }

    fn text(&mut self, text: &str) {
        if text.chars().all(char::is_whitespace) {
            // Whitespace still separates words; it just does not open a line or take the bullet.
            if !self.bullet {
                self.raw.push_str(text);
            }
            return;
        }
        if self.bullet {
            self.raw.push_str("- ");
            self.bullet = false;
        }
        self.raw.push_str(text);
        self.content = true;
    }

    /// A link closed. Its address follows the wording in parentheses unless the wording already
    /// shows it (`<a href="https://x.dk/a">x.dk/a</a>`), so the target survives as text a reader can
    /// open; a link with no wording (an image) leaves just the address.
    fn link_target(&mut self, href: &str, start: usize) {
        let bare = |url: &str| {
            let url = url.trim().trim_end_matches('/');
            url.split_once("://")
                .map_or(url, |(_, rest)| rest)
                .to_owned()
        };
        let wording = self.raw.get(start..).unwrap_or_default();
        if wording.contains(&bare(href)) {
            return;
        }
        if wording.trim().is_empty() {
            self.text(href);
        } else {
            self.text(&format!(" ({href})"));
        }
    }

    fn line_break(&mut self) {
        if self.content {
            self.raw.push('\n');
            self.content = false;
        }
    }

    /// A block ended: a list marker still owed here belonged to an empty item.
    fn end_block(&mut self) {
        self.line_break();
        self.bullet = false;
    }

    fn list_item(&mut self) {
        self.end_block();
        self.bullet = true;
    }

    fn finish(&self) -> String {
        normalize(&self.raw)
    }
}

impl Dropped {
    fn matches(self, name: &[u8]) -> bool {
        match self {
            Dropped::Script => name == b"script",
            Dropped::Style => name == b"style",
        }
    }
}

fn dropped_element(name: &[u8]) -> Option<Dropped> {
    match name {
        b"script" => Some(Dropped::Script),
        b"style" => Some(Dropped::Style),
        _ => None,
    }
}

/// Elements that end the current line; inline elements (`b`, `i`, `span`, `a`, ...) do not.
fn is_block(name: &[u8]) -> bool {
    matches!(
        name,
        b"address"
            | b"article"
            | b"aside"
            | b"blockquote"
            | b"body"
            | b"dd"
            | b"details"
            | b"dialog"
            | b"div"
            | b"dl"
            | b"dt"
            | b"fieldset"
            | b"figcaption"
            | b"figure"
            | b"footer"
            | b"form"
            | b"h1"
            | b"h2"
            | b"h3"
            | b"h4"
            | b"h5"
            | b"h6"
            | b"header"
            | b"hr"
            | b"html"
            | b"main"
            | b"nav"
            | b"ol"
            | b"p"
            | b"pre"
            | b"section"
            | b"summary"
            | b"table"
            | b"tbody"
            | b"td"
            | b"tfoot"
            | b"th"
            | b"thead"
            | b"tr"
            | b"ul"
    )
}

/// Collapses every whitespace run (including the `U+00A0` of `&nbsp;`) to one space, trims the
/// line ends, and joins the remaining lines with a single `\n`. Empty lines disappear.
fn normalize(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for line in raw.split('\n') {
        let mut words = line.split_whitespace();
        let Some(first) = words.next() else {
            continue;
        };
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(first);
        for word in words {
            out.push(' ');
            out.push_str(word);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{note_text, to_plain_text};

    #[test]
    fn plain_text_is_kept_unchanged_apart_from_whitespace() {
        assert_eq!(
            to_plain_text("Læs kapitel 3 og lav opgave 4."),
            "Læs kapitel 3 og lav opgave 4."
        );
        assert_eq!(
            to_plain_text("  Læs\n\n  kapitel\t3  "),
            "Læs\nkapitel 3",
            "runs of whitespace collapse and the ends are trimmed"
        );
        assert_eq!(to_plain_text(""), "");
        assert_eq!(to_plain_text("   \n\t "), "");
    }

    #[test]
    fn paragraphs_and_line_breaks_stay_readable() {
        assert_eq!(
            to_plain_text("<p>Første afsnit</p><p>Andet afsnit</p>"),
            "Første afsnit\nAndet afsnit"
        );
        assert_eq!(
            to_plain_text("<div>Linje et<br>Linje to<br/>Linje tre</div>"),
            "Linje et\nLinje to\nLinje tre"
        );
        assert_eq!(
            to_plain_text("<h2>Overskrift</h2><p>Brødtekst</p>"),
            "Overskrift\nBrødtekst"
        );
        assert_eq!(
            to_plain_text("<table><tr><td>Fag</td><td>Timer</td></tr></table>"),
            "Fag\nTimer"
        );
    }

    #[test]
    fn nested_inline_formatting_never_reaches_the_text() {
        assert_eq!(
            to_plain_text("<p>Læs <strong><em>kapitel 3</em></strong> grundigt.</p>"),
            "Læs kapitel 3 grundigt."
        );
        assert_eq!(
            to_plain_text("Skriv <span class=\"fk\"><b>navn</b></span> og <u>dato</u>."),
            "Skriv navn og dato."
        );
        assert_eq!(
            to_plain_text("<b>Læs</b> <i>kapitel 3</i>"),
            "Læs kapitel 3",
            "a space between two inline elements still separates the words"
        );
        assert_eq!(
            to_plain_text("<P CLASS=\"x\">STORT</P>"),
            "STORT",
            "tag names are case-insensitive"
        );
    }

    #[test]
    fn links_keep_their_wording_and_a_web_target() {
        assert_eq!(
            to_plain_text(
                "Se <a href=\"https://example.invalid/side\" title=\"Synthetic\">denne side</a>."
            ),
            "Se denne side (https://example.invalid/side)."
        );
        assert_eq!(
            to_plain_text("<a href=\"https://example.invalid/side/\">example.invalid/side</a>"),
            "example.invalid/side",
            "wording that already shows the address is not repeated"
        );
        assert_eq!(
            to_plain_text("<a href=\"https://example.invalid/x\"><img alt=\"x\"></a>"),
            "https://example.invalid/x",
            "a link with no wording leaves its address"
        );
        assert_eq!(
            to_plain_text(
                "<a href=\"javascript:alert(1)\">a</a> <a href=\"/relative\">b</a> \
                 <a href=\"https://x.invalid/a b\">c</a>"
            ),
            "a b c",
            "only clean http(s) targets are kept"
        );
        assert_eq!(
            to_plain_text("<p title=\"a > b\">Citattegn i attributten</p>"),
            "Citattegn i attributten",
            "a '>' inside a quoted attribute does not end the tag"
        );
        assert_eq!(
            to_plain_text("<img src=\"https://example.invalid/x.png\" alt=\"Skjult alt\">"),
            "",
            "images have no readable text"
        );
    }

    #[test]
    fn lists_keep_one_line_per_item() {
        assert_eq!(
            to_plain_text("<ul><li>Første punkt</li><li>Andet punkt</li></ul>"),
            "- Første punkt\n- Andet punkt"
        );
        assert_eq!(
            to_plain_text("<ol><li><p>Nummer et</p></li><li>Nummer to</li></ol>"),
            "- Nummer et\n- Nummer to"
        );
        assert_eq!(
            to_plain_text("<ul><li></li></ul>Tekst"),
            "Tekst",
            "an empty item leaves no bare bullet"
        );
    }

    #[test]
    fn danish_entities_are_decoded() {
        assert_eq!(
            to_plain_text("&aelig; &oslash; &aring; &AElig; &Oslash; &Aring;"),
            "æ ø å Æ Ø Å"
        );
        assert_eq!(
            to_plain_text("&#230; &#248; &#229; &#xE6;"),
            "æ ø å æ",
            "decimal and hexadecimal references"
        );
        assert_eq!(
            to_plain_text("R&amp;D &lt;tag&gt; &quot;citat&quot; &nbsp;slut"),
            "R&D <tag> \"citat\" slut",
            "markup-looking text from entities stays literal text"
        );
        assert_eq!(
            to_plain_text("Prisen er 50 &euro; og 12&nbsp;kr."),
            "Prisen er 50 € og 12 kr."
        );
    }

    #[test]
    fn script_and_style_contents_are_dropped_including_their_markup() {
        assert_eq!(
            to_plain_text(
                "<p>Før</p><script>var skjult = \"<b>hemmelig</b>\";</script>\
                 <style>p { color: red }</style><p>Efter</p>"
            ),
            "Før\nEfter"
        );
        assert_eq!(
            to_plain_text("<script src=\"https://example.invalid/app.js\"></script>Synligt"),
            "Synligt"
        );
        assert_eq!(
            to_plain_text("<style>body { display: none }</style>"),
            "",
            "a style-only description has no text"
        );
        assert_eq!(
            to_plain_text("Start<script>uafsluttet = 1"),
            "Start",
            "an unterminated script drops only its own content"
        );
        assert_eq!(
            to_plain_text("Før<SCRIPT>var x = 1;</SCRIPT>Efter"),
            "FørEfter",
            "dropped elements are recognised in any case"
        );
    }

    #[test]
    fn malformed_markup_degrades_to_text() {
        assert_eq!(
            to_plain_text("<p>Uafsluttet <b>fed tekst<p>Nyt afsnit"),
            "Uafsluttet fed tekst\nNyt afsnit"
        );
        assert_eq!(
            to_plain_text("Regn ud: 3 < 5 og 7 > 2"),
            "Regn ud: 3 < 5 og 7 > 2",
            "a lone angle bracket stays text"
        );
        assert_eq!(to_plain_text("<p>a< b</p>"), "a< b");
        assert_eq!(to_plain_text("</div>Løsrevet</b>"), "Løsrevet");
        assert_eq!(to_plain_text("<!-- kommentar -->Synligt"), "Synligt");
        assert_eq!(to_plain_text("&ukendt; og &"), "&ukendt; og &");
        assert_eq!(
            to_plain_text("<p>Åbent <b>fed tekst"),
            "Åbent fed tekst",
            "an unclosed inline tag leaves its text"
        );
    }

    #[test]
    fn notes_convert_only_when_they_carry_markup() {
        assert_eq!(
            note_text(
                "<p>List of devices: <a href=\"https://example.org/bog\" rel=\"noopener\">bogen</a></p>"
            ),
            "List of devices: bogen (https://example.org/bog)"
        );
        assert_eq!(
            note_text("R&amp;D"),
            "R&D",
            "a character reference alone is markup"
        );
        assert_eq!(
            note_text("  Husk bog\n\nog lommeregner  "),
            "Husk bog\n\nog lommeregner",
            "plain text keeps its blank lines and is only trimmed"
        );
        assert_eq!(
            note_text("a < b & c > d"),
            "a < b & c > d",
            "prose comparisons are not tags"
        );
        assert_eq!(note_text("R & D; 5<6"), "R & D; 5<6");
        assert_eq!(note_text(""), "");
    }

    #[test]
    fn note_text_is_idempotent() {
        for raw in [
            "<p>Et</p><p>To &amp; tre</p>",
            "Plain\n\ntext",
            "<ul><li>a</li></ul>",
        ] {
            let once = note_text(raw);
            assert_eq!(note_text(&once), once, "{raw}");
        }
    }
}
