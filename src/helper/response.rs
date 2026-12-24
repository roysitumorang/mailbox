use axum::Json;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use crate::build;
use crate::models::AppError;

// A task_local is a value that belongs to one request, as a value in the
// context.Context does in Go. The request middleware sets it.
tokio::task_local! {
    pub static REQUEST_ID: String;
}

/// The ID of the running request, or "" outside one.
pub fn request_id() -> String {
    REQUEST_ID.try_with(|id| id.clone()).unwrap_or_default()
}

/// The envelope of every answer.
#[derive(Serialize)]
struct Envelope<T> {
    code: u16,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<T>,
    app: &'static str,
    request_id: String,
}

/// Answers with data in the envelope.
pub fn write<T: Serialize>(status: StatusCode, data: Option<T>) -> Response {
    let message = status.canonical_reason().unwrap_or_default().to_string();
    write_message(status, message, data)
}

fn write_message<T: Serialize>(status: StatusCode, message: String, data: Option<T>) -> Response {
    let envelope = Envelope {
        code: status.as_u16(),
        message,
        data,
        app: build::APP_NAME,
        request_id: request_id(),
    };
    (status, Json(envelope)).into_response()
}

// The only place that turns an error into a response, so controllers just
// return their errors. A trait is an interface: Axum calls this method for every
// handler that returns Err.
impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        match self {
            AppError::Known { status, message } => {
                let mut response = write_message::<()>(status, message, None);
                if status == StatusCode::UNAUTHORIZED {
                    // makes a browser ask for the password
                    response.headers_mut().insert(
                        header::WWW_AUTHENTICATE,
                        HeaderValue::from_static("Basic realm=\"mailbox\", charset=\"UTF-8\""),
                    );
                }
                response
            }
            AppError::Unexpected(error) => {
                tracing::error!("{error:#}");
                write_message::<()>(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "something went wrong".to_string(),
                    None,
                )
            }
        }
    }
}
