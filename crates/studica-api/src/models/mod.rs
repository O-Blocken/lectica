//! Studica endpoint URLs and DTOs. Everything that names a Studica URL or JSON field lives
//! under this module. Optional or volatile fields use `#[serde(default)]` so minor KMD schema
//! tweaks do not crash deserialization.
//!
//! Mapped resources are KMD OAuth (`auth`), permissions/schools (`permission`), student profiles
//! (`student`), SessionPlan (`schedule`), school-administration lookups and the school calendar
//! (`administration`) and published exams (`exams`). `test_double` exists only under `cfg(test)`
//! and is not a real Studica endpoint.

pub mod administration;
pub mod auth;
pub mod endpoint;
pub mod exams;
pub mod permission;
pub mod schedule;
pub mod student;
pub mod teams;
pub(crate) mod temporal;

#[cfg(test)]
pub(crate) mod test_double;

pub use endpoint::{Endpoint, render_path};

pub(crate) fn null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de> + Default,
{
    Ok(<Option<T> as serde::Deserialize<'de>>::deserialize(deserializer)?.unwrap_or_default())
}

/// Deserializes a JSON string, number, or `null` into a `String`.
///
/// Studica returns some metadata fields (such as `sessionNorm`) as JSON numbers live while
/// sanitized fixtures carry placeholder strings; accepting both keeps deserialization resilient
/// without dropping `Eq` on the DTO.
pub(crate) fn string_or_number<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct Visitor;

    impl<'de> serde::de::Visitor<'de> for Visitor {
        type Value = String;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a string, number, or null")
        }

        fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
            Ok(value.to_owned())
        }

        fn visit_string<E: serde::de::Error>(self, value: String) -> Result<Self::Value, E> {
            Ok(value)
        }

        fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<Self::Value, E> {
            Ok(value.to_string())
        }

        fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<Self::Value, E> {
            Ok(value.to_string())
        }

        fn visit_f64<E: serde::de::Error>(self, value: f64) -> Result<Self::Value, E> {
            Ok(value.to_string())
        }

        fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(String::new())
        }

        fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(String::new())
        }

        fn visit_some<D: serde::Deserializer<'de>>(
            self,
            deserializer: D,
        ) -> Result<Self::Value, D::Error> {
            deserializer.deserialize_any(self)
        }
    }

    deserializer.deserialize_option(Visitor)
}
