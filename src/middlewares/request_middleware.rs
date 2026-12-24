use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use axum::extract::{MatchedPath, Request};
use axum::http::{HeaderName, HeaderValue, header};
use axum::middleware::Next;
use axum::response::Response;
use chrono::Utc;
use tracing::Instrument;

use crate::helper::REQUEST_ID;

const X_REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");

// requests run at the same time, so the counter must be atomic
static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Gives every request an ID, and logs it. The log has the route instead of the
/// URL, because a search can hold personal data.
pub async fn handle_request(request: Request, next: Next) -> Response {
    let id = read_or_make_id(&request);
    let method = request.method().to_string();
    let route = match request.extensions().get::<MatchedPath>() {
        Some(path) => path.as_str().to_string(),
        None => String::new(),
    };
    let started = Instant::now();

    // every log line inside a span gets the fields of the span
    let span = tracing::info_span!("request", request_id = %id);
    let handler = next.run(request).instrument(span.clone());
    let mut response = REQUEST_ID.scope(id.clone(), handler).await;

    span.in_scope(|| {
        tracing::info!(
            method,
            route,
            status = response.status().as_u16(),
            latency_ms = started.elapsed().as_millis() as u64,
            "request"
        );
    });

    let headers = response.headers_mut();
    if let Ok(value) = HeaderValue::from_str(&id) {
        headers.insert(X_REQUEST_ID, value);
    }
    // a browser must not guess that a file is something else than its type
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

/// Keeps the ID that the caller sent, or makes one from the time and a counter.
fn read_or_make_id(request: &Request) -> String {
    if let Some(value) = request.headers().get(X_REQUEST_ID)
        && let Ok(value) = value.to_str()
        && !value.is_empty()
        && value.len() <= 100
    {
        return value.to_string();
    }
    let number = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{:x}-{:x}", Utc::now().timestamp_micros(), number)
}
