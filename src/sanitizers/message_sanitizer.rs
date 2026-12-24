use std::collections::HashMap;

use serde::Deserialize;

use super::query_text;
use crate::models::{AppError, AppResult, DEFAULT_LIMIT, MAX_LIMIT, MessageFilter, UpdateMessage};

const MIN_SEARCH_LENGTH: usize = 3;
const MAX_SEARCH_LENGTH: usize = 200;

/// Reads the query of the list.
pub fn find_messages(query: &HashMap<String, String>) -> AppResult<MessageFilter> {
    let mut filter = MessageFilter {
        limit: DEFAULT_LIMIT,
        ..Default::default() // the other fields are None
    };
    if let Some(value) = query_text(query, "limit") {
        match value.parse::<i64>() {
            Ok(limit) if (1..=MAX_LIMIT).contains(&limit) => filter.limit = limit,
            _ => return Err(AppError::invalid("limit", "must be 1 to 100")),
        }
    }
    if let Some(value) = query_text(query, "before_id") {
        filter.before_id = Some(super::id("before_id", &value)?);
    }
    if let Some(value) = query_text(query, "is_read") {
        match value.as_str() {
            "true" => filter.is_read = Some(true),
            "false" => filter.is_read = Some(false),
            _ => return Err(AppError::invalid("is_read", "must be true or false")),
        }
    }
    if let Some(value) = query_text(query, "recipient") {
        // only A to Z, because SQLite's lower() changes no other letters
        filter.recipient = Some(value.to_ascii_lowercase());
    }
    if let Some(value) = query_text(query, "search") {
        // saved texts have single spaces too
        let words: Vec<&str> = value.split_whitespace().collect();
        let search = words.join(" ");
        let length = search.chars().count();
        if !(MIN_SEARCH_LENGTH..=MAX_SEARCH_LENGTH).contains(&length) {
            return Err(AppError::invalid("search", "must be 3 to 200 characters"));
        }
        filter.search = Some(search);
    }
    Ok(filter)
}

/// Reads the body of an update.
pub fn update_message(body: &[u8]) -> AppResult<UpdateMessage> {
    // a struct can be declared inside the only function that needs it
    #[derive(Deserialize)]
    struct Body {
        is_read: Option<bool>,
    }
    let Ok(body) = serde_json::from_slice::<Body>(body) else {
        return Err(AppError::invalid_body());
    };
    match body.is_read {
        Some(is_read) => Ok(UpdateMessage { is_read }),
        None => Err(AppError::invalid("is_read", "is required")),
    }
}
