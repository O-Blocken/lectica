use mitid_auth::broker::{BrokerParameters, BrokerRedirect};
use serde_json::json;
use url::Url;

#[test]
fn parses_generic_aux_without_mapping_a_studica_location() -> Result<(), Box<dyn std::error::Error>>
{
    let parameters = BrokerParameters::from_aux(json!({
        "coreClient": {"checksum": "qrvM"},
        "parameters": {
            "authenticationSessionId": "session-secret",
            "apiUrl": "https://mitid.example.test/"
        }
    }))?;
    assert_eq!(parameters.authentication_session_id(), "session-secret");
    assert_eq!(parameters.client_hash(), "aabbcc");
    assert_eq!(
        parameters.api_base_url().map(Url::as_str),
        Some("https://mitid.example.test/")
    );
    let debug = format!("{parameters:?}");
    assert!(!debug.contains("session-secret"));
    assert!(!debug.contains("aabbcc"));
    Ok(())
}

#[test]
fn aux_api_origin_is_optional() -> Result<(), Box<dyn std::error::Error>> {
    let parameters = BrokerParameters::from_aux(json!({
        "coreClient": {"checksum": "qrvM"},
        "parameters": {"authenticationSessionId": "session-secret"}
    }))?;
    assert!(parameters.api_base_url().is_none());
    Ok(())
}

#[test]
fn rejects_an_empty_aux_session_id() {
    let result = BrokerParameters::from_aux(json!({
        "coreClient": {"checksum": "qrvM"},
        "parameters": {"authenticationSessionId": ""}
    }));
    assert!(result.is_err());
}

#[test]
fn rejects_empty_client_hashes() {
    assert!(BrokerParameters::new("session-secret", "").is_err());
    assert!(
        BrokerParameters::from_aux(json!({
            "coreClient": {"checksum": ""},
            "parameters": {"authenticationSessionId": "session-secret"}
        }))
        .is_err()
    );
}

#[test]
fn broker_debug_omits_sensitive_api_url_query_values() -> Result<(), Box<dyn std::error::Error>> {
    let parameters = BrokerParameters::new("session-secret", "aabb")?.with_api_base_url(
        Url::parse("https://mitid.example.test/?access_token=url-secret")?,
    );
    assert!(!format!("{parameters:?}").contains("url-secret"));
    Ok(())
}

#[test]
fn broker_redirect_debug_omits_a_sensitive_location() -> Result<(), Box<dyn std::error::Error>> {
    let redirect = BrokerRedirect::new(Url::parse(
        "https://service.example.test/callback?code=redirect-secret",
    )?);
    assert!(!format!("{redirect:?}").contains("redirect-secret"));
    Ok(())
}

#[test]
fn aux_schema_errors_do_not_leak_the_offending_value() {
    // A JSON type mismatch makes serde's message quote the offending value; the error must
    // not, through Display, Debug or the source() chain.
    let error = BrokerParameters::from_aux(json!({
        "coreClient": {"checksum": "qrvM"},
        "parameters": "LEAKED_BROKER_SECRET"
    }))
    .unwrap_err();
    let mut rendered = format!("{error:?} {error}");
    let mut source = std::error::Error::source(&error);
    while let Some(inner) = source {
        rendered.push_str(&format!(" {inner:?} {inner}"));
        source = inner.source();
    }
    assert!(!rendered.contains("LEAKED_BROKER_SECRET"));
}
