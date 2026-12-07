//! Permission-management endpoints and DTOs.

use reqwest::Method;
use serde::Deserialize;

use super::{Endpoint, null_default};

const AVAILABLE_SCHOOLS: &str = "/api-permission-management/AvailableSchools";
const AUTHORIZATION_CLAIMS: &str = "/api-permission-management/AuthorizationClaims";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AvailableSchool {
    #[serde(default, deserialize_with = "null_default")]
    pub school_code: String,
    #[serde(default, deserialize_with = "null_default")]
    pub school_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthorizationClaims {
    #[serde(default, deserialize_with = "null_default")]
    pub permissions: Vec<String>,
    #[serde(default, deserialize_with = "null_default")]
    pub roles: Vec<String>,
    #[serde(default, deserialize_with = "null_default")]
    pub school_code: String,
    #[serde(default, deserialize_with = "null_default")]
    pub subject_id: String,
    #[serde(default, deserialize_with = "null_default")]
    pub user_roles: Vec<UserRole>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserRole {
    #[serde(default, deserialize_with = "null_default")]
    pub entity_id: String,
    #[serde(default, deserialize_with = "null_default")]
    pub role_name: String,
}

pub(crate) fn available_schools_endpoint() -> Endpoint<'static> {
    Endpoint::new(AVAILABLE_SCHOOLS, Method::GET, AVAILABLE_SCHOOLS)
}

pub(crate) fn authorization_claims_endpoint() -> Endpoint<'static> {
    Endpoint::new(AUTHORIZATION_CLAIMS, Method::GET, AUTHORIZATION_CLAIMS)
}
