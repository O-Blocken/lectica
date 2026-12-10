//! HTML-to-plain-text conversion for Studica homework descriptions.
//!
//! Teams sends a lesson's homework `description` as an HTML fragment. The domain model (and with
//! it the SQLite cache and every view) must only ever see readable text, so the mapping boundary
//! in [`crate::teams_source`] converts the description here.
//!
//! The conversion is lossy by design and in one direction only: element markup, attributes and
//! the contents of `script`/`style` are dropped, block boundaries and `<br>` become line breaks,
//! list items get a `- ` bullet, character references are decoded and whitespace is collapsed.
//! Nothing is fetched, re-encoded as HTML or rendered; the output is plain text.
//!
//! The scanner is intentionally tiny and self-contained: `studica-core` must not pull a browser
//! or renderer dependency, and only the shapes above need to survive. Unrecognised markup
//! degrades to text instead of failing, so a malformed description still yields something
//! readable.

use std::borrow::Cow;

/// Element types whose text content is never shown to the reader.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Dropped {
    Script,
    Style,
}

/// Converts an HTML fragment into the plain text the domain model stores.
pub fn to_plain_text(html: &str) -> String {
    let mut out = Writer::new(html.len());
    let mut cursor = 0;
    let mut dropped: Option<Dropped> = None;
    while cursor < html.len() {
        let rest = &html[cursor..];
        if let Some(kind) = dropped {
            match rest.find("</") {
                None => break,
                Some(offset) => {
                    let at = cursor + offset;
                    let release = end_tag(&html[at..])
                        .filter(|(name, _)| kind.matches(name))
                        .map(|(_, end)| end);
                    if let Some(end) = release {
                        dropped = None;
                        cursor = at + end;
                        continue;
                    }
                    cursor = at + 2;
                }
            }
            continue;
        }

        let Some(offset) = rest.find(['<', '&']) else {
            out.text(rest);
            break;
        };
        let at = cursor + offset;
        out.text(&html[cursor..at]);
        let rest = &html[at..];
        if rest.as_bytes()[0] == b'&' {
            cursor = at + out.entity(rest);
            continue;
        }

        if rest.starts_with("<!--") {
            cursor = at + terminated(rest, "-->");
        } else if rest.starts_with("<![CDATA[") {
            cursor = at + terminated(rest, "]]>");
        } else if rest.starts_with("<!") || rest.starts_with("<?") {
            cursor = at + tag_end(rest.as_bytes(), 2);
        } else if let Some((name, end, self_closing)) = start_tag(rest) {
            let name = name.to_ascii_lowercase();
            if let Some(kind) = dropped_element(&name) {
                if !self_closing {
                    dropped = Some(kind);
                }
            } else {
                match name.as_str() {
                    "br" => out.line_break(),
                    "li" => out.list_item(),
                    _ if is_block(&name) => out.line_break(),
                    _ => {}
                }
            }
            cursor = at + end;
        } else if let Some((name, end)) = end_tag(rest) {
            if is_block(&name.to_ascii_lowercase()) {
                out.end_block();
            }
            cursor = at + end;
        } else {
            out.text("<");
            cursor = at + 1;
        }
    }
    out.finish()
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

    /// Decodes the character reference at the start of `rest` and returns the bytes consumed.
    /// Unknown or unterminated references stay literal text.
    fn entity(&mut self, rest: &str) -> usize {
        match decode_entity(rest) {
            Some((text, consumed)) => {
                self.text(text.as_ref());
                consumed
            }
            None => {
                self.text("&");
                1
            }
        }
    }

    fn finish(&self) -> String {
        normalize(&self.raw)
    }
}

impl Dropped {
    fn matches(self, name: &str) -> bool {
        match self {
            Dropped::Script => name.eq_ignore_ascii_case("script"),
            Dropped::Style => name.eq_ignore_ascii_case("style"),
        }
    }
}

fn dropped_element(name: &str) -> Option<Dropped> {
    match name {
        "script" => Some(Dropped::Script),
        "style" => Some(Dropped::Style),
        _ => None,
    }
}

/// Elements that end the current line; inline elements (`b`, `i`, `span`, `a`, ...) do not.
fn is_block(name: &str) -> bool {
    matches!(
        name,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "body"
            | "dd"
            | "details"
            | "dialog"
            | "div"
            | "dl"
            | "dt"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hr"
            | "html"
            | "main"
            | "nav"
            | "ol"
            | "p"
            | "pre"
            | "section"
            | "summary"
            | "table"
            | "tbody"
            | "td"
            | "tfoot"
            | "th"
            | "thead"
            | "tr"
            | "ul"
    )
}

/// A start tag's name, the byte just past its `>`, and whether it closed itself.
///
/// A tag cut off by the end of input counts as a complete tag, so its dangling markup is
/// dropped like the parsers do instead of leaking into the text.
fn start_tag(input: &str) -> Option<(&str, usize, bool)> {
    let bytes = input.as_bytes();
    if bytes.first() != Some(&b'<') || !bytes.get(1).is_some_and(|byte| byte.is_ascii_alphabetic())
    {
        return None;
    }
    let mut cursor = 1;
    while bytes.get(cursor).is_some_and(|byte| is_name_byte(*byte)) {
        cursor += 1;
    }
    let name = &input[1..cursor];
    let end = tag_end(bytes, cursor);
    Some((name, end, is_self_closing(bytes, end)))
}

/// Whether the tag ending at `end` closed itself (`<br/>`, `<img />`).
fn is_self_closing(bytes: &[u8], end: usize) -> bool {
    let Some(gt) = end
        .checked_sub(1)
        .filter(|gt| bytes.get(*gt) == Some(&b'>'))
    else {
        return false;
    };
    let mut probe = gt;
    while probe > 0 && bytes[probe - 1].is_ascii_whitespace() {
        probe -= 1;
    }
    probe > 0 && bytes[probe - 1] == b'/'
}

/// An end tag's name and the byte just past its `>`; `None` when the shape is not a tag.
fn end_tag(input: &str) -> Option<(&str, usize)> {
    let bytes = input.as_bytes();
    if !input.starts_with("</") || !bytes.get(2).is_some_and(|byte| byte.is_ascii_alphabetic()) {
        return None;
    }
    let mut cursor = 2;
    while bytes.get(cursor).is_some_and(|byte| is_name_byte(*byte)) {
        cursor += 1;
    }
    let name = &input[2..cursor];
    while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
        cursor += 1;
    }
    match bytes.get(cursor) {
        None => Some((name, input.len())),
        Some(b'>') => Some((name, cursor + 1)),
        Some(_) => None,
    }
}

/// The byte just past the tag's `>`, ignoring `>` inside quoted attribute values. A tag cut off
/// by the end of input ends at the end of input.
fn tag_end(bytes: &[u8], from: usize) -> usize {
    let mut cursor = from;
    let mut quote = 0u8;
    while let Some(byte) = bytes.get(cursor) {
        if quote != 0 {
            if *byte == quote {
                quote = 0;
            }
        } else if *byte == b'"' || *byte == b'\'' {
            quote = *byte;
        } else if *byte == b'>' {
            return cursor + 1;
        }
        cursor += 1;
    }
    bytes.len()
}

fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b':')
}

/// The byte just past `closing`, or the end of input when it never appears.
fn terminated(input: &str, closing: &str) -> usize {
    input
        .find(closing)
        .map_or(input.len(), |at| at + closing.len())
}

/// The decoded text of the character reference at the start of `rest`, plus the bytes consumed.
fn decode_entity(rest: &str) -> Option<(Cow<'static, str>, usize)> {
    let body = rest.strip_prefix('&')?;
    let semicolon = body.find(';')?;
    let name = body.get(..semicolon)?;
    if name.is_empty() || name.len() > 32 {
        return None;
    }
    let consumed = semicolon + 2;
    if let Some(value) = name.strip_prefix('#') {
        let code = if let Some(hex) = value.strip_prefix('x').or_else(|| value.strip_prefix('X')) {
            u32::from_str_radix(hex, 16).ok()?
        } else {
            value.parse::<u32>().ok()?
        };
        let decoded = char::from_u32(code).unwrap_or('\u{fffd}');
        return Some((Cow::Owned(decoded.to_string()), consumed));
    }
    named_entity(name).map(|text| (Cow::Borrowed(text), consumed))
}

/// The named character references homework text actually carries: the XML basics, Latin-1
/// accents, Danish letters and common typographic marks.
fn named_entity(name: &str) -> Option<&'static str> {
    Some(match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => "\u{a0}",
        "aelig" => "æ",
        "AElig" => "Æ",
        "oslash" => "ø",
        "Oslash" => "Ø",
        "aring" => "å",
        "Aring" => "Å",
        "auml" => "ä",
        "Auml" => "Ä",
        "ouml" => "ö",
        "Ouml" => "Ö",
        "uuml" => "ü",
        "Uuml" => "Ü",
        "szlig" => "ß",
        "eacute" => "é",
        "Eacute" => "É",
        "egrave" => "è",
        "Egrave" => "È",
        "ecirc" => "ê",
        "Ecirc" => "Ê",
        "agrave" => "à",
        "Agrave" => "À",
        "acirc" => "â",
        "Acirc" => "Â",
        "ccedil" => "ç",
        "Ccedil" => "Ç",
        "ntilde" => "ñ",
        "Ntilde" => "Ñ",
        "iacute" => "í",
        "Iacute" => "Í",
        "oacute" => "ó",
        "Oacute" => "Ó",
        "uacute" => "ú",
        "Uacute" => "Ú",
        "yacute" => "ý",
        "Yacute" => "Ý",
        "thorn" => "þ",
        "Thorn" => "Þ",
        "eth" => "ð",
        "ETH" => "Ð",
        "ndash" => "–",
        "mdash" => "—",
        "hellip" => "…",
        "laquo" => "«",
        "raquo" => "»",
        "lsquo" => "‘",
        "rsquo" => "’",
        "ldquo" => "“",
        "rdquo" => "”",
        "sect" => "§",
        "deg" => "°",
        "middot" => "·",
        "euro" => "€",
        "times" => "×",
        "divide" => "÷",
        "plusmn" => "±",
        "frac12" => "½",
        "frac14" => "¼",
        "frac34" => "¾",
        "copy" => "©",
        "reg" => "®",
        "trade" => "™",
        _ => return None,
    })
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
    use super::to_plain_text;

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
            to_plain_text("<P CLASS=\"x\">STORT</P>"),
            "STORT",
            "tag names are case-insensitive"
        );
    }

    #[test]
    fn links_keep_their_wording_but_not_their_target() {
        assert_eq!(
            to_plain_text(
                "Se <a href=\"https://example.invalid/side\" title=\"Synthetic\">denne side</a>."
            ),
            "Se denne side."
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
}
