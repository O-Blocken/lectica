//! Serde helpers for Studica's observed date-only and local `HH:MM` formats.

use jiff::civil::{Date, Time};
use serde::{Deserialize, Deserializer};

pub(crate) fn deserialize_date<'de, D>(deserializer: D) -> Result<Date, D::Error>
where
    D: Deserializer<'de>,
{
    let value = String::deserialize(deserializer)?;
    value
        .parse()
        .map_err(|_| serde::de::Error::custom("expected date in YYYY-MM-DD format"))
}

pub(crate) fn deserialize_time<'de, D>(deserializer: D) -> Result<Time, D::Error>
where
    D: Deserializer<'de>,
{
    let value = String::deserialize(deserializer)?;
    parse_time(&value).ok_or_else(|| serde::de::Error::custom("expected time in HH:MM format"))
}

pub(crate) fn deserialize_optional_time<'de, D>(deserializer: D) -> Result<Option<Time>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<String>::deserialize(deserializer)?;
    value.map_or(Ok(None), |value| {
        parse_time(&value)
            .map(Some)
            .ok_or_else(|| serde::de::Error::custom("expected time in HH:MM format"))
    })
}

fn parse_time(value: &str) -> Option<Time> {
    if value.len() == 5 {
        format!("{value}:00").parse().ok()
    } else {
        value.parse().ok()
    }
}
