#![allow(clippy::expect_used)]

use super::{MitIdError, parse_authorization_response, parse_forms, redirect_target};
use crate::{api::PollResponse, html::extract_js_string_assignment, transport::HttpResponse};
use proptest::prelude::*;
use serde_json::json;
use url::Url;

proptest! {
    #[test]
    fn hidden_fields_decode_entities_and_ignore_visible_inputs(value in "[a-z0-9]{1,32}") {
        let html = format!(
            "<form method=POST action='/next?first=1&amp;second=2'>\
             <input value='{value}&amp;end' type=hidden name=sample>\
             <input name=visible value=ignored><input type=password name=password>\
             <button name=option value=choice>Continue</button></form>"
        );
        let forms = parse_forms(&html);
        let [form] = forms.as_slice() else {
            return Err(TestCaseError::fail("expected one form"));
        };
        let expected = format!("{value}&end");
        prop_assert_eq!(&form.action, "/next?first=1&second=2");
        prop_assert_eq!(&form.method, "post");
        prop_assert_eq!(form.hidden_value("sample"), Some(expected.as_str()));
        prop_assert_eq!(form.hidden_inputs.len(), 1);
        prop_assert!(form.button_value("option", "choice"));
    }

    #[test]
    fn malformed_html_and_inline_assignments_are_total(
        parts in prop::collection::vec(
            prop_oneof![
                any::<char>().prop_map(|ch| ch.to_string()),
                prop::sample::select(vec![
                    "<form", "</form>", "<input", "\"", "'", "&amp;", "<!--", "let uuid =",
                    "const challenge =", "\\", "\0",
                ]).prop_map(str::to_owned),
            ],
            0..96,
        ),
    ) {
        let input = parts.concat();
        let forms = parse_forms(&input);
        let fields: usize = forms.iter().map(|form| form.hidden_inputs.len()).sum();
        prop_assert!(fields <= input.len() / "<input".len());
        let _ = extract_js_string_assignment(&input, "uuid");
        let _ = extract_js_string_assignment(&input, "challenge");
    }

    #[test]
    fn percent_encoded_redirect_fields_round_trip(
        code in ".{1,32}",
        state in ".{1,32}",
        duplicate in any::<bool>(),
    ) {
        let base = Url::parse("https://example.invalid/start").expect("synthetic URL");
        let mut target = base.join("/callback/").expect("relative target");
        target.query_pairs_mut().append_pair("code", &code).append_pair("state", &state);
        if duplicate {
            target.query_pairs_mut().append_pair("state", &state);
        }
        let response = HttpResponse::new(302, Vec::new()).with_header(
            "Location", target[url::Position::BeforePath..].to_owned(),
        );
        let target = redirect_target(&response, &base, "redirect test").expect("relative location");
        match parse_authorization_response(&target) {
            Ok(parsed) if !duplicate => {
                prop_assert_eq!(parsed.code(), code);
                prop_assert_eq!(parsed.state(), state);
            }
            Err(MitIdError::UnexpectedPage { .. }) if duplicate => {}
            _ => return Err(TestCaseError::fail("unexpected redirect parser result")),
        }
    }

    #[test]
    fn poll_qr_fields_decode_or_return_json_type_errors(counter in any::<u64>()) {
        let mut poll = json!({
            "status": "pending", "channelBindingValue": "synthetic-binding",
            "updateCount": counter, "confirmation": null,
        });
        let parsed: PollResponse = serde_json::from_value(poll.clone()).expect("valid poll");
        prop_assert_eq!(parsed.update_count, Some(counter));
        prop_assert_eq!(parsed.channel_binding_value.as_deref(), Some("synthetic-binding"));
        prop_assert!(!parsed.confirmation);

        poll["updateCount"] = json!(counter.to_string());
        let result: Result<PollResponse, serde_json::Error> = serde_json::from_value(poll);
        prop_assert!(result.is_err_and(|error| error.is_data()));
    }
}

#[test]
fn malformed_redirects_have_typed_errors() {
    let base = Url::parse("https://example.invalid/callback/").expect("synthetic URL");
    let response = HttpResponse::new(302, Vec::new());
    assert!(matches!(
        redirect_target(&response, &base, "redirect test"),
        Err(MitIdError::UnexpectedPage { .. })
    ));
    let response = response.with_header("Location", "https://[");
    assert!(matches!(
        redirect_target(&response, &base, "redirect test"),
        Err(MitIdError::Url(_))
    ));
    assert!(matches!(
        parse_authorization_response(&base),
        Err(MitIdError::MissingField { field: "code", .. })
    ));
}
