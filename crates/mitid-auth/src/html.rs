//! Small HTML/inline-script extraction helpers for broker pages.
//!
//! Only hidden input values and submit-button choices are retained. Text,
//! email and password inputs are ignored so an unexpected school-password page
//! cannot accidentally turn into credential handling.

use html5gum::{StartTag, Token, Tokenizer};

pub(crate) struct HtmlButton {
    pub name: String,
    pub value: Option<String>,
}

pub(crate) struct HtmlForm {
    pub action: String,
    pub method: String,
    pub hidden_inputs: Vec<(String, String)>,
    pub buttons: Vec<HtmlButton>,
}

impl HtmlForm {
    pub fn hidden_value(&self, name: &str) -> Option<&str> {
        self.hidden_inputs
            .iter()
            .find(|(field, _)| field == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn button_value(&self, name: &str, value: &str) -> bool {
        self.buttons
            .iter()
            .any(|button| button.name == name && button.value.as_deref() == Some(value))
    }
}

fn attribute(tag: &StartTag<()>, name: &str) -> Option<String> {
    tag.attributes
        .get(name.as_bytes())
        .map(|value| String::from_utf8_lossy(&value.value).into_owned())
}

pub(crate) fn parse_forms(html: &str) -> Vec<HtmlForm> {
    let mut forms: Vec<HtmlForm> = Vec::new();
    let mut current_form = None;
    for token in Tokenizer::new(html).flatten() {
        match token {
            Token::StartTag(tag) => {
                let name = String::from_utf8_lossy(&tag.name);
                if name == "form" {
                    forms.push(HtmlForm {
                        action: attribute(&tag, "action").unwrap_or_default(),
                        method: attribute(&tag, "method")
                            .unwrap_or_else(|| "get".to_owned())
                            .to_ascii_lowercase(),
                        hidden_inputs: Vec::new(),
                        buttons: Vec::new(),
                    });
                    current_form = Some(forms.len() - 1);
                    continue;
                }
                let Some(form_index) = current_form else {
                    continue;
                };
                if name == "input" {
                    let input_type = attribute(&tag, "type")
                        .unwrap_or_else(|| "text".to_owned())
                        .to_ascii_lowercase();
                    if input_type != "hidden" {
                        continue;
                    }
                    let Some(field_name) = attribute(&tag, "name") else {
                        continue;
                    };
                    if field_name.is_empty() {
                        continue;
                    }
                    let value = attribute(&tag, "value").unwrap_or_default();
                    forms[form_index].hidden_inputs.push((field_name, value));
                } else if name == "button" {
                    let button_type = attribute(&tag, "type")
                        .unwrap_or_else(|| "submit".to_owned())
                        .to_ascii_lowercase();
                    if button_type != "submit" {
                        continue;
                    }
                    forms[form_index].buttons.push(HtmlButton {
                        name: attribute(&tag, "name").unwrap_or_default(),
                        value: attribute(&tag, "value"),
                    });
                }
            }
            Token::EndTag(tag) if tag.name == b"form" => current_form = None,
            _ => {}
        }
    }
    forms
}

/// Extracts a simple `let|const|var name = "..."` assignment from inline
/// script. It intentionally supports string literals only, not expression
/// evaluation. Returned values stay inside the login state and are never logged.
pub(crate) fn extract_js_string_assignment(html: &str, variable: &str) -> Option<String> {
    for keyword in ["let", "const", "var"] {
        for (offset, _) in html.match_indices(keyword) {
            let bytes = html.as_bytes();
            if (offset > 0 && is_identifier_byte(bytes[offset - 1]))
                || bytes
                    .get(offset + keyword.len())
                    .is_some_and(|byte| is_identifier_byte(*byte))
            {
                continue;
            }
            let mut cursor = offset + keyword.len();
            cursor = skip_whitespace(bytes, cursor);
            if !html[cursor..].starts_with(variable) {
                continue;
            }
            cursor += variable.len();
            if bytes
                .get(cursor)
                .is_some_and(|byte| is_identifier_byte(*byte))
            {
                continue;
            }
            cursor = skip_whitespace(bytes, cursor);
            if bytes.get(cursor) != Some(&b'=') {
                continue;
            }
            cursor = skip_whitespace(bytes, cursor + 1);
            if let Some((value, _)) = parse_js_string(html, cursor) {
                return Some(value);
            }
        }
    }
    None
}

fn is_identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$')
}

fn skip_whitespace(bytes: &[u8], mut cursor: usize) -> usize {
    while bytes
        .get(cursor)
        .is_some_and(|byte| byte.is_ascii_whitespace())
    {
        cursor += 1;
    }
    cursor
}

fn parse_js_string(input: &str, start: usize) -> Option<(String, usize)> {
    let bytes = input.as_bytes();
    let quote = *bytes.get(start)?;
    if !matches!(quote, b'\'' | b'"') {
        return None;
    }
    let mut output = Vec::new();
    let mut cursor = start + 1;
    while let Some(byte) = bytes.get(cursor).copied() {
        if byte == quote {
            return String::from_utf8(output)
                .ok()
                .map(|value| (value, cursor + 1));
        }
        if byte == b'\\' {
            cursor += 1;
            let escaped = bytes.get(cursor).copied()?;
            match escaped {
                b'n' => output.push(b'\n'),
                b'r' => output.push(b'\r'),
                b't' => output.push(b'\t'),
                b'\\' | b'\'' | b'"' | b'/' => output.push(escaped),
                _ => return None,
            }
        } else {
            output.push(byte);
        }
        cursor += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{extract_js_string_assignment, parse_forms};

    #[test]
    fn forms_handle_attribute_order_quoting_and_entities() {
        let forms = parse_forms(
            r#"<form action='/adfs/ls/?one=1&amp;two=2' method=POST>
                <input value='synthetic&amp;value' name='SAMLResponse' type=hidden>
                <input name='RelayState' type='hidden' value=synthetic-relay>
                <input name='Password' type='password' value='never-retained'>
                <button value='nemlogin3' name='selectedIdp' type='submit'>Continue</button>
            </form>"#,
        );
        assert_eq!(forms.len(), 1);
        let form = &forms[0];
        assert_eq!(form.action, "/adfs/ls/?one=1&two=2");
        assert_eq!(form.method, "post");
        assert_eq!(form.hidden_value("SAMLResponse"), Some("synthetic&value"));
        assert_eq!(form.hidden_value("RelayState"), Some("synthetic-relay"));
        assert_eq!(form.hidden_inputs.len(), 2);
        assert!(form.button_value("selectedIdp", "nemlogin3"));
    }

    #[test]
    fn inline_session_assignments_support_quotes_and_whitespace() {
        let script = r#"<script>
            let uuid = '00000000-0000-4000-8000-000000000001';
            const challenge = "synthetic-challenge";
        </script>"#;
        assert_eq!(
            extract_js_string_assignment(script, "uuid").as_deref(),
            Some("00000000-0000-4000-8000-000000000001")
        );
        assert_eq!(
            extract_js_string_assignment(script, "challenge").as_deref(),
            Some("synthetic-challenge")
        );
        assert_eq!(extract_js_string_assignment(script, "missing"), None);
    }

    #[test]
    fn button_value_requires_matching_name_and_value() {
        let forms = parse_forms(
            r#"<form action="/login" method="post">
                <button name="selectedIdp" value="unilogin">Unilogin</button>
                <button name="other" value="nemlogin3">Other</button>
            </form>"#,
        );
        let form = &forms[0];
        assert_eq!(form.buttons.len(), 2);
        assert!(form.button_value("selectedIdp", "unilogin"));
        assert!(!form.button_value("selectedIdp", "nemlogin3"));
        assert!(!form.button_value("missing", "unilogin"));
    }

    #[test]
    fn inputs_after_a_closed_form_are_not_attributed_to_it() {
        let forms = parse_forms(
            r#"<form action="/first"><input type="hidden" name="inside" value="1"></form>
               <input type="hidden" name="outside" value="2">
               <button name="selectedIdp" value="nemlogin3">Stray</button>"#,
        );
        assert_eq!(forms.len(), 1);
        assert_eq!(forms[0].hidden_value("inside"), Some("1"));
        assert_eq!(forms[0].hidden_value("outside"), None);
        assert!(forms[0].buttons.is_empty());
    }

    #[test]
    fn inline_assignments_respect_identifier_boundaries() {
        let script = r#"<script>
            outlet uuid = 'prefixed-keyword';
            let uuidSuffix = 'longer-name';
            let_ uuid = 'suffixed-keyword';
            let uuid = 'real';
        </script>"#;
        assert_eq!(
            extract_js_string_assignment(script, "uuid").as_deref(),
            Some("real")
        );
    }

    #[test]
    fn inline_assignments_decode_escapes_and_reject_unknown_ones() {
        let script = r#"let challenge = "a\nb\rc\td\\e\'f\"g\/h";"#;
        assert_eq!(
            extract_js_string_assignment(script, "challenge").as_deref(),
            Some("a\nb\rc\td\\e'f\"g/h")
        );
        assert_eq!(
            extract_js_string_assignment(r#"let challenge = "bad\x41";"#, "challenge"),
            None
        );
        assert_eq!(
            extract_js_string_assignment(r#"let challenge = "unterminated"#, "challenge"),
            None
        );
    }
}
