use axum::extract::{Request, State};
use axum::http::{HeaderMap, header};
use axum::middleware::Next;
use axum::response::Response;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use subtle::ConstantTimeEq;

use crate::config::Credentials;
use crate::models::{AppError, AppResult};

/// Lets a request in when it has the right password (HTTP basic
/// authentication), or when none is set.
pub async fn authenticate(
    State(credentials): State<Option<Credentials>>,
    request: Request,
    next: Next,
) -> AppResult<Response> {
    if let Some(credentials) = credentials
        && !is_allowed(&credentials, request.headers())
    {
        return Err(AppError::unauthorized());
    }
    Ok(next.run(request).await)
}

fn is_allowed(credentials: &Credentials, headers: &HeaderMap) -> bool {
    let Some(value) = headers.get(header::AUTHORIZATION) else {
        return false;
    };
    let Ok(value) = value.to_str() else {
        return false;
    };
    let Some((scheme, encoded)) = value.split_once(' ') else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("Basic") {
        return false;
    }
    let Ok(decoded) = STANDARD.decode(encoded.trim()) else {
        return false;
    };
    let expected = format!("{}:{}", credentials.username, credentials.password);
    // takes equally long for every wrong password, so the time tells nothing
    decoded.ct_eq(expected.as_bytes()).into()
}
