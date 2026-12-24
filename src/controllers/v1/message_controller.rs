use std::collections::HashMap;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;

use crate::helper;
use crate::models::AppResult;
use crate::sanitizers;
use crate::services::MessageService;

// If a browser opens this answer as a page, the page can run and load nothing.
const NO_CONTENT_POLICY: &str = "default-src 'none'; sandbox";

/// Shows, updates and deletes the messages.
#[derive(Clone)]
pub struct MessageController {
    message_service: MessageService,
}

// Axum fills the parameters of each function from the request, by their types:
// State is the controller itself, Path the parts in {}, Query what is after the
// question mark, and Bytes the body.
impl MessageController {
    pub fn new(message_service: MessageService) -> MessageController {
        MessageController { message_service }
    }

    /// Returns the routes under `/v1`.
    pub fn routes(self) -> Router {
        Router::new()
            .route("/messages", get(Self::index).delete(Self::delete_all))
            .route(
                "/messages/{message_id}",
                get(Self::show).patch(Self::update).delete(Self::delete),
            )
            .route("/messages/{message_id}/source", get(Self::source))
            .route(
                "/messages/{message_id}/attachments/{number}",
                get(Self::attachment),
            )
            .with_state(self)
    }

    /// Lists the messages, newest first.
    async fn index(
        State(controller): State<MessageController>,
        Query(query): Query<HashMap<String, String>>,
    ) -> AppResult<Response> {
        let filter = sanitizers::find_messages(&query)?;
        let page = controller.message_service.find_messages(filter).await?;
        Ok(helper::write(StatusCode::OK, Some(page)))
    }

    /// Answers with one message and its contents.
    async fn show(
        State(controller): State<MessageController>,
        Path(message_id): Path<String>,
    ) -> AppResult<Response> {
        let id = sanitizers::id("message_id", &message_id)?;
        let message = controller.message_service.find_message(id).await?;
        Ok(helper::write(StatusCode::OK, Some(message)))
    }

    /// Answers with the email as it arrived.
    async fn source(
        State(controller): State<MessageController>,
        Path(message_id): Path<String>,
    ) -> AppResult<Response> {
        let id = sanitizers::id("message_id", &message_id)?;
        let content = controller.message_service.find_source(id).await?;
        // Axum makes a response out of a tuple: first the headers, then the body
        let headers = [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            (header::CONTENT_SECURITY_POLICY, NO_CONTENT_POLICY),
        ];
        Ok((headers, content).into_response())
    }

    /// Answers with the content of an attachment.
    async fn attachment(
        State(controller): State<MessageController>,
        Path((message_id, number)): Path<(String, String)>,
    ) -> AppResult<Response> {
        let id = sanitizers::id("message_id", &message_id)?;
        let number = sanitizers::number("number", &number)?;
        let response = controller
            .message_service
            .find_attachment(id, number)
            .await?;

        // the type comes from the email, so it can be nonsense
        let content_type = match HeaderValue::from_str(&response.attachment.content_type) {
            Ok(value) => value,
            Err(_) => HeaderValue::from_static("application/octet-stream"),
        };
        let disposition = format!(
            "attachment; filename*=UTF-8''{}",
            percent_encode(&response.attachment.filename)
        );
        let headers = [
            (header::CONTENT_TYPE, content_type),
            (
                header::CONTENT_DISPOSITION,
                HeaderValue::from_str(&disposition).expect("only ASCII after the encoding"),
            ),
            (
                header::CONTENT_SECURITY_POLICY,
                HeaderValue::from_static(NO_CONTENT_POLICY),
            ),
        ];
        Ok((headers, response.content).into_response())
    }

    /// Marks a message as read or unread.
    async fn update(
        State(controller): State<MessageController>,
        Path(message_id): Path<String>,
        body: Bytes,
    ) -> AppResult<Response> {
        let id = sanitizers::id("message_id", &message_id)?;
        let request = sanitizers::update_message(&body)?;
        let message = controller
            .message_service
            .update_message(id, request)
            .await?;
        Ok(helper::write(StatusCode::OK, Some(message)))
    }

    async fn delete(
        State(controller): State<MessageController>,
        Path(message_id): Path<String>,
    ) -> AppResult<Response> {
        let id = sanitizers::id("message_id", &message_id)?;
        controller.message_service.delete_message(id).await?;
        // ::<()> says which type the missing data would have
        Ok(helper::write::<()>(StatusCode::OK, None))
    }

    async fn delete_all(State(controller): State<MessageController>) -> AppResult<Response> {
        controller.message_service.delete_messages().await?;
        Ok(helper::write::<()>(StatusCode::OK, None))
    }
}

/// Writes every byte except letters, digits, "-", "_" and "." as %XX, so that a
/// file name with any character fits in a header.
fn percent_encode(text: &str) -> String {
    let mut encoded = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}
