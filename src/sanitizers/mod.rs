//! Reads requests: trims, normalises and checks the fields, so that services
//! get clean values.

mod message_sanitizer;

pub use message_sanitizer::{find_messages, update_message};

use std::collections::HashMap;

use crate::models::{AppError, AppResult};

/// Reads an ID from the path.
pub fn id(field: &str, value: &str) -> AppResult<i64> {
    match value.parse::<i64>() {
        Ok(id) if id > 0 => Ok(id),
        _ => Err(AppError::invalid(field, "is not an ID")),
    }
}

/// Reads the number of an attachment from the path, from 1.
pub fn number(field: &str, value: &str) -> AppResult<usize> {
    match value.parse::<usize>() {
        Ok(number) if number > 0 => Ok(number),
        _ => Err(AppError::invalid(field, "must be a number from 1")),
    }
}

/// Reads an optional field of the query, trimmed. An empty one is absent.
fn query_text(query: &HashMap<String, String>, field: &str) -> Option<String> {
    let value = query.get(field)?.trim();
    if value.is_empty() {
        return None;
    }
    Some(value.to_string())
}
