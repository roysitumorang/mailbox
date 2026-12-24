use serde::Serialize;

use crate::helper::serialize_optional_id;

pub const DEFAULT_LIMIT: i64 = 20;
pub const MAX_LIMIT: i64 = 100;

/// One page of a list, newest first. `next_before_id` is the `before_id` of the
/// next page, absent on the last one.
// T is any type, as in Go's Page[T any]
#[derive(Debug, Serialize)]
pub struct Page<T> {
    pub rows: Vec<T>,
    #[serde(
        serialize_with = "serialize_optional_id",
        skip_serializing_if = "Option::is_none"
    )]
    pub next_before_id: Option<i64>,
}
