//! Reads single variables. An empty variable counts as absent.

use std::env;

pub fn optional_string(name: &str, fallback: &str) -> String {
    match env::var(name) {
        Ok(value) if !value.is_empty() => value,
        _ => fallback.to_string(),
    }
}

/// Reads a whole number of at least 1.
pub fn optional_number(name: &str, fallback: u32) -> Result<u32, String> {
    let value = optional_string(name, "");
    if value.is_empty() {
        return Ok(fallback);
    }
    match value.parse::<u32>() {
        Ok(number) if number > 0 => Ok(number),
        _ => Err(format!("env {name} must be a positive number")),
    }
}

pub fn optional_port(name: &str, fallback: u16) -> Result<u16, String> {
    let value = optional_string(name, "");
    if value.is_empty() {
        return Ok(fallback);
    }
    match value.parse::<u16>() {
        Ok(port) if port > 0 => Ok(port),
        _ => Err(format!("env {name} must be a port from 1 to 65535")),
    }
}
