//! How values look in the JSON of the API, the same as in the Go services.

use chrono::{DateTime, SecondsFormat, Utc};
use serde::Serializer;

/// Writes an ID as a string: JavaScript rounds large numbers.
pub fn serialize_id<S: Serializer>(id: &i64, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&id.to_string())
}

pub fn serialize_optional_id<S: Serializer>(
    id: &Option<i64>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match id {
        Some(id) => serialize_id(id, serializer),
        None => serializer.serialize_none(),
    }
}

/// Writes a time in UTC with microseconds: "2026-12-21T13:53:32.123456Z".
pub fn serialize_timestamp<S: Serializer>(
    time: &DateTime<Utc>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&time.to_rfc3339_opts(SecondsFormat::Micros, true))
}
