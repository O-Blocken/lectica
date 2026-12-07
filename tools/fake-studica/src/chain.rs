//! KMD OAuth2 authorize/token endpoints and SAML / Unilogin / NemLog-in HTML hops
//! (hops 1–10 and 22–28 of the Studica MitID login chain).

use std::collections::HashMap;

use axum::{
    Form, Json,
    extract::{Query, State},
    http::{
        HeaderMap, StatusCode,
        header::{COOKIE, LOCATION, SET_COOKIE},
    },
    response::{Html, IntoResponse, Response},
};
use base64::{Engine as _, engine::general_purpose};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;
use uuid::Uuid;

use crate::state::{
    AuthCodeRecord, LoginFlow, MitIdSession, RefreshTokenRecord, RequestOrigin, SharedState,
    random_hex, random_token,
};

const STIL_BOT_CHECK_URL: &str = "https://security-check.stil.dk/challenge";

fn redirect_response(status: StatusCode, location: &str, set_cookie: Option<&str>) -> Response {
    let mut builder = Response::builder()
        .status(status)
        .header(LOCATION, location);
    if let Some(cookie) = set_cookie {
        builder = builder.header(SET_COOKIE, cookie);
    }
    builder
        .body(axum::body::Body::empty())
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn cookie_value<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    for raw in headers.get_all(COOKIE) {
        let Ok(text) = raw.to_str() else {
            continue;
        };
        for pair in text.split(';') {
            let mut parts = pair.trim().splitn(2, '=');
            if let (Some(k), Some(v)) = (parts.next(), parts.next())
                && k == name
            {
                return Some(v);
            }
        }
    }
    None
}

fn html_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Hop 1 and Hop 2: `GET /adfs/oauth2/authorize/`
pub async fn kmd_authorize(
    State(state): State<SharedState>,
    origin: RequestOrigin,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    // Hop 2: RedirectToIdentityProvider is present -> 302 to KMD idpproxy.
    if params.contains_key("RedirectToIdentityProvider") {
        let flow_id = cookie_value(&headers, "KISession")
            .map(str::to_owned)
            .or_else(|| {
                let st = params.get("state")?;
                let guard = state.inner.lock().ok()?;
                guard
                    .flows
                    .values()
                    .find(|f| &f.state == st)
                    .map(|f| f.flow_id.clone())
            });
        let Some(flow_id) = flow_id else {
            return (StatusCode::BAD_REQUEST, "unknown OAuth session").into_response();
        };
        let idpproxy_base = origin.origin_for("idpproxy.identity.kmd.dk");
        let location = format!(
            "{idpproxy_base}/saml/v1.0/ServiceProviderInitiatedLogin/unilogin-idp-prod\
             ?SAMLRequest=fake-saml-request&RelayState={flow_id}\
             &SigAlg=http%3A%2F%2Fwww.w3.org%2F2001%2F04%2Fxmldsig-more%23rsa-sha256\
             &Signature=fake-signature"
        );
        return redirect_response(StatusCode::FOUND, &location, None);
    }

    // Hop 1: validate OAuth + PKCE parameters and create a LoginFlow.
    let response_type = params.get("response_type").map(String::as_str);
    let challenge_method = params.get("code_challenge_method").map(String::as_str);
    let (Some(client_id), Some(redirect_uri), Some(oauth_state), Some(code_challenge)) = (
        params.get("client_id").filter(|s| !s.is_empty()),
        params.get("redirect_uri").filter(|s| !s.is_empty()),
        params.get("state").filter(|s| !s.is_empty()),
        params.get("code_challenge").filter(|s| !s.is_empty()),
    ) else {
        return (
            StatusCode::BAD_REQUEST,
            "missing OAuth authorize parameters",
        )
            .into_response();
    };
    if response_type != Some("code") || challenge_method != Some("S256") {
        return (
            StatusCode::BAD_REQUEST,
            "response_type=code and code_challenge_method=S256 are required",
        )
            .into_response();
    }

    let flow_id = Uuid::new_v4().to_string();
    let flow = LoginFlow {
        flow_id: flow_id.clone(),
        client_id: client_id.clone(),
        redirect_uri: redirect_uri.clone(),
        state: oauth_state.clone(),
        nonce: params.get("nonce").cloned().unwrap_or_default(),
        code_challenge: code_challenge.clone(),
        verification_token: random_token("rvt"),
        session_uuid: Uuid::new_v4().to_string(),
        challenge: random_token("chl"),
        mitid_auth_code: None,
    };
    if let Ok(mut guard) = state.inner.lock() {
        guard.flows.insert(flow_id.clone(), flow);
        guard.latest_flow_id = Some(flow_id.clone());
    }

    let identity_base = origin.origin_for("identity.kmd.dk");
    let Ok(mut next_url) = Url::parse(&format!("{identity_base}/adfs/oauth2/authorize/")) else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    {
        let mut pairs = next_url.query_pairs_mut();
        for (key, value) in &params {
            if key == "domain_hint" {
                pairs.append_pair("RedirectToIdentityProvider", value);
            } else {
                pairs.append_pair(key, value);
            }
        }
        if !params.contains_key("domain_hint") {
            pairs.append_pair("RedirectToIdentityProvider", "unilogin-idp-prod");
        }
    }
    let cookie = format!("KISession={flow_id}; Path=/; HttpOnly");
    redirect_response(StatusCode::FOUND, next_url.as_str(), Some(&cookie))
}

/// Hop 3: `GET /saml/v1.0/ServiceProviderInitiatedLogin/unilogin-idp-prod`
pub async fn kmd_idpproxy_sp_login(
    State(state): State<SharedState>,
    origin: RequestOrigin,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if state.inner.lock().is_ok_and(|guard| guard.bot_check_armed) {
        return redirect_response(StatusCode::FOUND, STIL_BOT_CHECK_URL, None);
    }
    let relay = params
        .get("RelayState")
        .cloned()
        .unwrap_or_else(|| "fake-relay".to_owned());
    let broker_base = origin.origin_for("broker.unilogin.dk");
    let location = format!(
        "{broker_base}/auth/realms/broker/protocol/saml-stil\
         ?SAMLRequest=fake-saml-request&RelayState={relay}&SigAlg=rsa-sha256&Signature=fake-sig"
    );
    redirect_response(StatusCode::FOUND, &location, None)
}

/// Hop 4: `GET /auth/realms/broker/protocol/saml-stil`
pub async fn unilogin_select_idp(
    State(state): State<SharedState>,
    origin: RequestOrigin,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if state.inner.lock().is_ok_and(|guard| guard.bot_check_armed) {
        return redirect_response(StatusCode::FOUND, STIL_BOT_CHECK_URL, None);
    }
    let flow_id = params.get("RelayState").cloned().unwrap_or_default();
    let broker_base = origin.origin_for("broker.unilogin.dk");
    let action = format!(
        "{broker_base}/auth/realms/broker/login-actions/authenticate\
         ?session_code={flow_id}&execution=fake-exec&client_id=studica&tab_id=fake-tab&client_data=fake-data"
    );
    let html = format!(
        "<!doctype html>\n<html><body>\n\
         <form method=\"post\" action=\"{}\">\n\
           <button type=\"submit\" name=\"selectedIdp\" value=\"other-idp\">Other</button>\n\
           <button type=\"submit\" name=\"selectedIdp\" value=\"nemlogin3\">MitID</button>\n\
         </form>\n\
         </body></html>\n",
        html_escape(&action)
    );
    Html(html).into_response()
}

/// Hop 5: `POST /auth/realms/broker/login-actions/authenticate`
pub async fn unilogin_authenticate(
    origin: RequestOrigin,
    Query(params): Query<HashMap<String, String>>,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    if form.get("selectedIdp").map(String::as_str) != Some("nemlogin3") {
        return (StatusCode::BAD_REQUEST, "expected selectedIdp=nemlogin3").into_response();
    }
    let session_code = params.get("session_code").cloned().unwrap_or_default();
    let broker_base = origin.origin_for("broker.unilogin.dk");
    let location = format!(
        "{broker_base}/auth/realms/broker/broker/nemlogin3/login\
         ?session_code={session_code}&client_id=studica&tab_id=fake-tab"
    );
    redirect_response(StatusCode::SEE_OTHER, &location, None)
}

/// Hop 6: `GET /auth/realms/broker/broker/nemlogin3/login`
pub async fn unilogin_broker_login(
    origin: RequestOrigin,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let flow_id = params.get("session_code").cloned().unwrap_or_default();
    let login_base = origin.origin_for("login.nemlog-in.dk");
    let location = format!(
        "{login_base}/idp/saml/3.0/?SAMLRequest=fake-nemlogin-req&RelayState={flow_id}\
         &SigAlg=rsa-sha256&Signature=fake-sig"
    );
    redirect_response(StatusCode::FOUND, &location, None)
}

/// Hop 7 (`login.nemlog-in.dk`) and Hop 8 (`nemlog-in.mitid.dk`): `GET /idp/saml/3.0/`
pub async fn nemlogin_saml(
    origin: RequestOrigin,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let flow_id = params.get("RelayState").cloned().unwrap_or_default();
    let is_mitid_host = if origin.is_multi_host_https() {
        origin.incoming_host_name() == "nemlog-in.mitid.dk"
    } else {
        params.get("_hop").map(String::as_str) == Some("mitid")
    };

    if !is_mitid_host {
        // Hop 7: 307 Temporary Redirect to nemlog-in.mitid.dk/idp/saml/3.0/
        let mitid_nemlogin_base = origin.origin_for("nemlog-in.mitid.dk");
        let hop_suffix = if origin.is_multi_host_https() {
            ""
        } else {
            "&_hop=mitid"
        };
        let location = format!(
            "{mitid_nemlogin_base}/idp/saml/3.0/?SAMLRequest=fake-nemlogin-req\
             &RelayState={flow_id}&SigAlg=rsa-sha256&Signature=fake-sig{hop_suffix}"
        );
        return redirect_response(StatusCode::TEMPORARY_REDIRECT, &location, None);
    }

    // Hop 8: 302 Found to /login/mitid, persisting flow_id in SessionUuid cookie.
    let cookie = format!("SessionUuid={flow_id}; Path=/; HttpOnly");
    redirect_response(StatusCode::FOUND, "/login/mitid", Some(&cookie))
}

/// Hop 9: `GET /login/mitid`
pub async fn nemlogin_page(State(state): State<SharedState>, headers: HeaderMap) -> Response {
    let flow = {
        let Ok(guard) = state.inner.lock() else {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        };
        let flow_id = cookie_value(&headers, "SessionUuid")
            .map(str::to_owned)
            .or_else(|| guard.latest_flow_id.clone());
        flow_id.and_then(|id| guard.flows.get(&id).cloned())
    };
    let Some(flow) = flow else {
        return (StatusCode::BAD_REQUEST, "missing NemLog-in session").into_response();
    };

    let html = format!(
        "<!doctype html>\n<html><body>\n\
         <form action=\"/login/mitid\" method=\"post\">\n\
           <input name=\"__RequestVerificationToken\" type=\"hidden\" value=\"{}\">\n\
           <input name=\"NewCulture\" type=\"hidden\" value=\"\">\n\
           <input id=\"MitIDUseConfirmed\" name=\"MitIDUseConfirmed\" type=\"hidden\" value=\"False\">\n\
           <input name=\"MitIDAuthCode\" type=\"hidden\" value=\"\">\n\
           <input name=\"MitIDAuthenticationCancelled\" type=\"hidden\" value=\"\">\n\
           <input name=\"MitIDCoreClientError\" type=\"hidden\" value=\"\">\n\
           <input name=\"SessionStorageActiveSessionUuid\" type=\"hidden\" value=\"\">\n\
           <input name=\"SessionStorageActiveChallenge\" type=\"hidden\" value=\"\">\n\
         </form>\n\
         <script>\n\
           let uuid = '{}';\n\
           let challenge = \"{}\";\n\
         </script>\n\
         </body></html>\n",
        html_escape(&flow.verification_token),
        html_escape(&flow.session_uuid),
        html_escape(&flow.challenge),
    );
    Html(html).into_response()
}

/// Hop 10: `POST /login/mitid/initialize`
pub async fn nemlogin_initialize(
    State(state): State<SharedState>,
    origin: RequestOrigin,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    let token = form
        .get("__RequestVerificationToken")
        .map(String::as_str)
        .unwrap_or_default();
    let session_uuid = form
        .get("SessionStorageActiveSessionUuid")
        .map(String::as_str)
        .unwrap_or_default();
    let challenge = form
        .get("SessionStorageActiveChallenge")
        .map(String::as_str)
        .unwrap_or_default();

    let Ok(mut guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let flow_id = guard
        .flows
        .values()
        .find(|f| {
            f.verification_token == token
                && f.session_uuid == session_uuid
                && f.challenge == challenge
        })
        .map(|f| f.flow_id.clone());
    let Some(flow_id) = flow_id else {
        return (
            StatusCode::BAD_REQUEST,
            "invalid NemLog-in initialize tokens",
        )
            .into_response();
    };

    let auth_session_id = Uuid::new_v4().to_string();
    let correlation_id = Uuid::new_v4().to_string();
    let mut client_hash_bytes = [0u8; 32];
    rand::fill(&mut client_hash_bytes);
    let client_hash_hex = hex::encode(client_hash_bytes);
    let client_checksum_b64 = general_purpose::STANDARD.encode(client_hash_bytes);
    // Distinct bootstrapper checksum (per MITID_PROTOCOL.md section 1).
    let bootstrapper_checksum_b64 = general_purpose::STANDARD.encode(b"fake-bootstrapper-checksum");

    guard.mitid_sessions.insert(
        auth_session_id.clone(),
        MitIdSession {
            auth_session_id: auth_session_id.clone(),
            flow_id,
            correlation_id: correlation_id.clone(),
            client_hash_hex,
            broker_security_context: "fake-broker-security-context".to_owned(),
            service_provider_name: "Studica".to_owned(),
            reference_text_header: "Log in to".to_owned(),
            reference_text_body: "Studica (local fake)".to_owned(),
            identified: false,
            authenticator_session_id: None,
            finalization_session_id: None,
        },
    );
    drop(guard);

    let mitid_base = origin.origin_for("www.mitid.dk");
    let aux_json = json!({
        "coreClient": {
            "algorithm": "SHA256",
            "checksum": client_checksum_b64,
            "coreClientHideHelpLink": "false",
            "url": format!("{mitid_base}/mitid-core-client-backend/v1/coreclient.fake.js"),
        },
        "parameters": {
            "apiUrl": format!("{mitid_base}/mitid-core-client-backend/v1/"),
            "assetsUrl": format!("{mitid_base}/assets/"),
            "authenticationSessionId": auth_session_id,
            "correlationId": correlation_id,
            "filtersPresent": "false",
            "language": "en",
            "logKey": "fake-log-key",
            "logUrl": format!("{mitid_base}/mitid-client-logging/v1/logs"),
        }
    });
    let Ok(aux_bytes) = serde_json::to_vec(&aux_json) else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let aux_b64 = general_purpose::STANDARD.encode(aux_bytes);

    Json(json!({
        "Algorithm": "SHA256",
        "Aux": aux_b64,
        "Checksum": bootstrapper_checksum_b64,
        "CoreClientUrl": format!("{mitid_base}/mitid-core-client-backend/v1/bootstrapper.fake.js"),
    }))
    .into_response()
}

/// Hop 22: `POST /login/mitid`
pub async fn nemlogin_complete(
    State(state): State<SharedState>,
    origin: RequestOrigin,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    let token = form
        .get("__RequestVerificationToken")
        .map(String::as_str)
        .unwrap_or_default();
    let confirmed = form
        .get("MitIDUseConfirmed")
        .map(String::as_str)
        .unwrap_or_default();
    let auth_code = form
        .get("MitIDAuthCode")
        .map(String::as_str)
        .unwrap_or_default();
    let session_uuid = form
        .get("SessionStorageActiveSessionUuid")
        .map(String::as_str)
        .unwrap_or_default();
    let challenge = form
        .get("SessionStorageActiveChallenge")
        .map(String::as_str)
        .unwrap_or_default();

    let flow_id = {
        let Ok(guard) = state.inner.lock() else {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        };
        guard
            .flows
            .values()
            .find(|f| {
                f.verification_token == token
                    && f.session_uuid == session_uuid
                    && f.challenge == challenge
                    && confirmed == "True"
                    && f.mitid_auth_code.as_deref() == Some(auth_code)
            })
            .map(|f| f.flow_id.clone())
    };
    let Some(flow_id) = flow_id else {
        return (StatusCode::BAD_REQUEST, "invalid MitID completion postback").into_response();
    };

    let broker_base = origin.origin_for("broker.unilogin.dk");
    let action = format!("{broker_base}/auth/realms/broker/broker/nemlogin3/endpoint");
    let html = format!(
        "<!doctype html>\n<html><body>\n\
         <form method=\"post\" action=\"{}\">\n\
           <input type=\"hidden\" name=\"RelayState\" value=\"{}\">\n\
           <input type=\"hidden\" name=\"SAMLResponse\" value=\"fake-nemlogin-saml-response\">\n\
           <input type=\"submit\" value=\"Continue\">\n\
         </form>\n\
         </body></html>\n",
        html_escape(&action),
        html_escape(&flow_id),
    );
    Html(html).into_response()
}

/// Hop 23: `POST /auth/realms/broker/broker/nemlogin3/endpoint`
pub async fn unilogin_broker_endpoint(
    origin: RequestOrigin,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    let Some(relay) = form.get("RelayState").filter(|s| !s.is_empty()) else {
        return (StatusCode::BAD_REQUEST, "missing RelayState").into_response();
    };
    if form.get("SAMLResponse").is_none_or(String::is_empty) {
        return (StatusCode::BAD_REQUEST, "missing SAMLResponse").into_response();
    }
    let broker_base = origin.origin_for("broker.unilogin.dk");
    let location = format!(
        "{broker_base}/auth/realms/broker/login-actions/post-broker-login\
         ?client_id=studica&tab_id=fake-tab&client_data=fake-data&session_code={relay}"
    );
    redirect_response(StatusCode::FOUND, &location, None)
}

/// Hop 24: `GET /auth/realms/broker/login-actions/post-broker-login`
pub async fn unilogin_post_broker_get(
    origin: RequestOrigin,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let session_code = params.get("session_code").cloned().unwrap_or_default();
    let broker_base = origin.origin_for("broker.unilogin.dk");
    let action = format!(
        "{broker_base}/auth/realms/broker/login-actions/post-broker-login\
         ?session_code={session_code}&execution=fake-exec&client_id=studica&tab_id=fake-tab&client_data=fake-data"
    );
    let html = format!(
        "<!doctype html>\n<html><body>\n\
         <form action=\"{}\" method=\"post\">\n\
           <button id=\"confirmation-button\" name=\"accept\" type=\"submit\">Continue</button>\n\
         </form>\n\
         </body></html>\n",
        html_escape(&action),
    );
    Html(html).into_response()
}

/// Hop 25: `POST /auth/realms/broker/login-actions/post-broker-login`
pub async fn unilogin_post_broker_post(
    origin: RequestOrigin,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let session_code = params.get("session_code").cloned().unwrap_or_default();
    let broker_base = origin.origin_for("broker.unilogin.dk");
    let location = format!(
        "{broker_base}/auth/realms/broker/broker/after-post-broker-login?session_code={session_code}"
    );
    redirect_response(StatusCode::FOUND, &location, None)
}

/// Hop 26: `GET /auth/realms/broker/broker/after-post-broker-login`
pub async fn unilogin_after_post_broker(
    origin: RequestOrigin,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let flow_id = params.get("session_code").cloned().unwrap_or_default();
    let idpproxy_base = origin.origin_for("idpproxy.identity.kmd.dk");
    let action =
        format!("{idpproxy_base}/saml/v1.0/IdentityProviderLoginResponse/unilogin-idp-prod");
    let html = format!(
        "<!doctype html>\n<html><body>\n\
         <form action=\"{}\" method=\"post\">\n\
           <input name=\"SAMLResponse\" type=\"hidden\" value=\"fake-broker-saml-response\">\n\
           <input type=\"hidden\" name=\"RelayState\" value=\"{}\">\n\
         </form>\n\
         </body></html>\n",
        html_escape(&action),
        html_escape(&flow_id),
    );
    Html(html).into_response()
}

/// Hop 27: `POST /saml/v1.0/IdentityProviderLoginResponse/unilogin-idp-prod`
pub async fn kmd_idpproxy_response(
    origin: RequestOrigin,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    let Some(relay) = form.get("RelayState").filter(|s| !s.is_empty()) else {
        return (StatusCode::BAD_REQUEST, "missing RelayState").into_response();
    };
    if form.get("SAMLResponse").is_none_or(String::is_empty) {
        return (StatusCode::BAD_REQUEST, "missing SAMLResponse").into_response();
    }
    let identity_base = origin.origin_for("identity.kmd.dk");
    let action = format!("{identity_base}/adfs/ls/");
    let html = format!(
        "<!doctype html>\n<html><body>\n\
         <form method=\"post\" action=\"{}\">\n\
           <input name=\"RelayState\" type=\"hidden\" value=\"{}\">\n\
           <input type=\"hidden\" name=\"SAMLResponse\" value=\"fake-kmd-saml-response\">\n\
         </form>\n\
         </body></html>\n",
        html_escape(&action),
        html_escape(relay),
    );
    Html(html).into_response()
}

/// Hop 28: `POST /adfs/ls/`
pub async fn kmd_adfs_ls(
    State(state): State<SharedState>,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    let Some(flow_id) = form.get("RelayState").filter(|s| !s.is_empty()) else {
        return (StatusCode::BAD_REQUEST, "missing RelayState").into_response();
    };
    if form.get("SAMLResponse").is_none_or(String::is_empty) {
        return (StatusCode::BAD_REQUEST, "missing SAMLResponse").into_response();
    }

    let Ok(mut guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let Some(flow) = guard.flows.get(flow_id).cloned() else {
        return (StatusCode::BAD_REQUEST, "unknown login flow").into_response();
    };

    let code = random_token("code");
    guard.auth_codes.insert(
        code.clone(),
        AuthCodeRecord {
            client_id: flow.client_id,
            redirect_uri: flow.redirect_uri.clone(),
            code_challenge: flow.code_challenge,
            used: false,
        },
    );
    drop(guard);

    let Ok(mut callback) = Url::parse(&flow.redirect_uri) else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    callback
        .query_pairs_mut()
        .append_pair("code", &code)
        .append_pair("state", &flow.state);

    redirect_response(StatusCode::FOUND, callback.as_str(), None)
}

/// KMD OAuth2 token endpoint: `POST /adfs/oauth2/token/`
pub async fn kmd_token(
    State(state): State<SharedState>,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    let grant_type = form.get("grant_type").map(String::as_str).unwrap_or("");
    let client_id = form.get("client_id").map(String::as_str).unwrap_or("");

    let Ok(mut guard) = state.inner.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let access_ttl = guard.config.access_token_ttl_secs;
    let refresh_ttl = guard.config.refresh_token_ttl_secs;

    match grant_type {
        "authorization_code" => {
            let code = form.get("code").map(String::as_str).unwrap_or("");
            let verifier = form.get("code_verifier").map(String::as_str).unwrap_or("");
            let redirect_uri = form.get("redirect_uri").map(String::as_str).unwrap_or("");

            let Some(record) = guard.auth_codes.get_mut(code) else {
                return oauth_error("invalid_grant", "unknown authorization code");
            };
            if record.used || record.client_id != client_id || record.redirect_uri != redirect_uri {
                return oauth_error("invalid_grant", "authorization code rejected");
            }
            let computed_challenge =
                general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
            if computed_challenge != record.code_challenge {
                return oauth_error("invalid_grant", "PKCE S256 verification failed");
            }
            record.used = true;

            let access_token = random_token("at");
            let refresh_token = random_token("rt");
            guard.access_tokens.insert(access_token.clone());
            guard.refresh_tokens.insert(
                refresh_token.clone(),
                RefreshTokenRecord {
                    client_id: client_id.to_owned(),
                    valid: true,
                },
            );

            token_json(&access_token, &refresh_token, access_ttl, refresh_ttl)
        }
        "refresh_token" => {
            let old_refresh = form.get("refresh_token").map(String::as_str).unwrap_or("");
            let Some(record) = guard.refresh_tokens.get_mut(old_refresh) else {
                return oauth_error("invalid_grant", "unknown refresh token");
            };
            if !record.valid || record.client_id != client_id {
                return oauth_error("invalid_grant", "refresh token expired or rotated");
            }
            // Rotate refresh token: invalidate old token, mint a fresh pair.
            record.valid = false;

            let access_token = random_token("at");
            let new_refresh = random_token("rt");
            guard.access_tokens.insert(access_token.clone());
            guard.refresh_tokens.insert(
                new_refresh.clone(),
                RefreshTokenRecord {
                    client_id: client_id.to_owned(),
                    valid: true,
                },
            );

            token_json(&access_token, &new_refresh, access_ttl, refresh_ttl)
        }
        _ => oauth_error("unsupported_grant_type", "unsupported grant_type"),
    }
}

fn oauth_error(error: &str, description: &str) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({
            "error": error,
            "error_description": description,
        })),
    )
        .into_response()
}

fn token_json(
    access_token: &str,
    refresh_token: &str,
    expires_in: u64,
    refresh_token_expires_in: u64,
) -> Response {
    let body: Value = json!({
        "access_token": access_token,
        "token_type": "bearer",
        "expires_in": expires_in,
        "refresh_token": refresh_token,
        "refresh_token_expires_in": refresh_token_expires_in,
        "resource": "urn:KMD-Studica-api.prod",
        "scope": "openid allatclaims urn:KMD-Studica-api.prod/user_impersonation",
        "id_token": format!("fake.id.{}", random_hex(8)),
    });
    Json(body).into_response()
}
