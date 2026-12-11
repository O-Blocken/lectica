use proptest::prelude::*;
use studica_core::html::to_plain_text;

proptest! {
    #[test]
    fn arbitrary_fragments_produce_normalized_plain_text(
        fragment in prop::collection::vec(
            prop_oneof![
                any::<char>().prop_map(|ch| ch.to_string()),
                prop::sample::select(vec![
                    "<p>", "</li>", "<br/>", "<script>", "</script>", "<style>", "</style>",
                    "<!--", "-->", "&amp;", "&#9999999999999;", "&nbsp;", "\r\n", "\0",
                ]).prop_map(str::to_owned),
            ],
            0..100,
        ).prop_map(|parts| parts.concat()),
    ) {
        let text = to_plain_text(&fragment);
        prop_assert_eq!(&text, text.trim());
        for line in text.lines() {
            let normalized = line.split_whitespace().collect::<Vec<_>>().join(" ");
            prop_assert!(!line.is_empty());
            prop_assert_eq!(line, normalized);
        }
    }

    #[test]
    fn formatted_homework_preserves_words_and_decodes_entities(
        words in prop::collection::vec("[a-zæøå]{1,12}", 1..12),
    ) {
        let fragment = format!("<ul><li>{}</li></ul>", words.join("</li><li>&nbsp;"));
        let expected = format!("- {}", words.join("\n- "));
        prop_assert_eq!(to_plain_text(&fragment), expected);
    }
}

#[test]
fn script_and_style_contents_are_hidden_with_trailing_slashes() {
    for tag in ["script", "style"] {
        let fragment = format!("Before<{tag}/>hidden</{tag}>After");
        assert_eq!(to_plain_text(&fragment), "BeforeAfter");
    }
}

#[test]
fn oversized_homework_stops_at_a_utf8_boundary() {
    let prefix = "x".repeat(256 * 1024 - 1);
    let fragment = format!("{prefix}æ after the limit");
    assert_eq!(to_plain_text(&fragment), prefix);
}
