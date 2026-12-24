use std::collections::HashMap;

use anyhow::Context;
use askama::Template;
use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use chrono::SecondsFormat;

use crate::helper;
use crate::models::{
    AppError, AppResult, Message, MessageDetail, MessageFilter, Recipient, RecipientKind,
};
use crate::sanitizers;
use crate::services::MessageService;

// The pages load only our own files, and show only our own pages in the frame.
const PAGE_POLICY: &str = "default-src 'self'; frame-src 'self'; frame-ancestors 'none'; \
                           base-uri 'none'; form-action 'self'";

// include_str! puts the file inside the program, as go:embed does
const STYLE: &str = include_str!("../../assets/style.css");
const SCRIPT: &str = include_str!("../../assets/app.js");
const ICON: &str = include_str!("../../assets/icon.svg");

/// Shows the web page. The routes under `/v1` are the API.
#[derive(Clone)]
pub struct PageController {
    message_service: MessageService,
}

/// The values of `templates/index.html`. Askama checks the template when the
/// service is compiled: a wrong name there is an error of the compiler. It also
/// escapes every value, so a `<script>` in a subject is only text.
#[derive(Template)]
#[template(path = "index.html")]
struct IndexPage {
    messages: Vec<Message>,
    unread: i64,
    search: String,
    only_unread: bool,
    is_older_page: bool,
    /// The filters and the page, to put after a link: "?search=code".
    query: String,
    query_without_page: String,
    older_link: Option<String>,
    /// Why the list is empty, when a filter is wrong.
    problem: Option<String>,
    detail: Option<MessageDetail>,
    has_remote_images: bool,
    /// The message in the link doesn't exist any more.
    is_missing: bool,
}

// The template calls these.
impl IndexPage {
    fn has_pane(&self) -> bool {
        self.detail.is_some() || self.is_missing
    }

    fn is_filtered(&self) -> bool {
        !self.search.is_empty() || self.only_unread
    }

    fn is_open(&self, id: &i64) -> bool {
        match &self.detail {
            Some(detail) => detail.message.id == *id,
            None => false,
        }
    }

    fn sender(&self, message: &Message) -> String {
        if message.sender_name.is_empty() {
            return message.sender_email.clone();
        }
        message.sender_name.clone()
    }

    fn subject(&self, message: &Message) -> String {
        if message.subject.is_empty() {
            return "(no subject)".to_string();
        }
        message.subject.clone()
    }

    /// "siti@example.com and 2 more".
    fn recipients(&self, message: &Message) -> String {
        match message.recipients.as_slice() {
            [] => "nobody".to_string(),
            [only] => only.email.clone(),
            [first, others @ ..] => format!("{} and {} more", first.email, others.len()),
        }
    }

    fn kind(&self, recipient: &Recipient) -> &'static str {
        match recipient.kind {
            RecipientKind::To => "To",
            RecipientKind::Cc => "Cc",
            RecipientKind::Bcc => "Bcc",
        }
    }

    /// The script turns it into the time zone of the reader.
    fn timestamp(&self, message: &Message) -> String {
        message
            .created_at
            .to_rfc3339_opts(SecondsFormat::Secs, true)
    }

    fn size(&self, bytes: &i64) -> String {
        if *bytes < 1024 {
            return format!("{bytes} bytes");
        }
        if *bytes < 1024 * 1024 {
            return format!("{:.1} KB", *bytes as f64 / 1024.0);
        }
        format!("{:.1} MB", *bytes as f64 / (1024.0 * 1024.0))
    }
}

impl PageController {
    pub fn new(message_service: MessageService) -> PageController {
        PageController { message_service }
    }

    pub fn routes(self) -> Router {
        Router::new()
            .route("/", get(Self::index))
            .route("/messages/{message_id}", get(Self::show))
            .route("/messages/{message_id}/html", get(Self::html))
            .route("/assets/style.css", get(Self::style))
            .route("/assets/app.js", get(Self::script))
            .route("/assets/icon.svg", get(Self::icon))
            .with_state(self)
    }

    /// Shows the list without a message.
    async fn index(
        State(controller): State<PageController>,
        Query(query): Query<HashMap<String, String>>,
    ) -> AppResult<Response> {
        let page = controller.list(&query).await?;
        render(&page)
    }

    /// Shows the list and one message.
    async fn show(
        State(controller): State<PageController>,
        Path(message_id): Path<String>,
        Query(query): Query<HashMap<String, String>>,
    ) -> AppResult<Response> {
        let mut page = controller.list(&query).await?;
        let id = sanitizers::id("message_id", &message_id)?;
        match controller.message_service.find_message(id).await {
            Ok(detail) => {
                page.has_remote_images = helper::has_remote_images(&detail.html);
                page.detail = Some(detail);
            }
            // someone deleted it, or it was one of the oldest
            Err(AppError::Known { .. }) => page.is_missing = true,
            Err(error) => return Err(error),
        }
        render(&page)
    }

    /// Answers with the HTML of an email, for the frame in the page. The HTML
    /// comes from outside, so the browser may run and load almost nothing.
    async fn html(
        State(controller): State<PageController>,
        Path(message_id): Path<String>,
        Query(query): Query<HashMap<String, String>>,
    ) -> AppResult<Response> {
        let id = sanitizers::id("message_id", &message_id)?;
        let html = controller.message_service.find_html(id).await?;

        let mut images = "data:";
        if query.get("remote_images").map(String::as_str) == Some("true") {
            images = "data: http: https:";
        }
        let policy = format!(
            "default-src 'none'; img-src {images}; style-src 'unsafe-inline'; \
             frame-ancestors 'self'; sandbox allow-popups allow-popups-to-escape-sandbox"
        );
        let headers = [
            (header::CONTENT_TYPE, "text/html; charset=utf-8".to_string()),
            (header::CONTENT_SECURITY_POLICY, policy),
            // a link has a token in it, which the next site must not see
            (header::REFERRER_POLICY, "no-referrer".to_string()),
        ];
        Ok((headers, html).into_response())
    }

    async fn style() -> Response {
        asset("text/css; charset=utf-8", STYLE)
    }

    async fn script() -> Response {
        asset("text/javascript; charset=utf-8", SCRIPT)
    }

    async fn icon() -> Response {
        asset("image/svg+xml", ICON)
    }

    /// Loads the list, which every page has.
    async fn list(&self, query: &HashMap<String, String>) -> AppResult<IndexPage> {
        let mut problem = None;
        let filter = match sanitizers::find_messages(query) {
            Ok(filter) => filter,
            Err(AppError::Known { message, .. }) => {
                problem = Some(message);
                MessageFilter::default()
            }
            Err(error) => return Err(error),
        };

        let mut page = IndexPage {
            messages: Vec::new(),
            unread: self.message_service.count_unread_messages().await?,
            search: query.get("search").cloned().unwrap_or_default(),
            only_unread: filter.is_read == Some(false),
            is_older_page: filter.before_id.is_some(),
            query: write_query(&filter, filter.before_id),
            query_without_page: write_query(&filter, None),
            older_link: None,
            problem,
            detail: None,
            has_remote_images: false,
            is_missing: false,
        };
        if page.problem.is_some() {
            return Ok(page);
        }
        let result = self.message_service.find_messages(&filter).await?;
        if result.next_before_id.is_some() {
            page.older_link = Some(format!("/{}", write_query(&filter, result.next_before_id)));
        }
        page.messages = result.rows;
        Ok(page)
    }
}

fn render(page: &IndexPage) -> AppResult<Response> {
    let html = page.render().context("render the page")?;
    let headers = [
        (header::CONTENT_SECURITY_POLICY, PAGE_POLICY),
        // the back button must not show deleted messages
        (header::CACHE_CONTROL, "no-store"),
        (header::REFERRER_POLICY, "no-referrer"),
    ];
    Ok((headers, Html(html)).into_response())
}

fn asset(content_type: &'static str, content: &'static str) -> Response {
    let headers = [
        (header::CONTENT_TYPE, content_type),
        // a new version of mailbox must not meet an old file
        (header::CACHE_CONTROL, "no-cache"),
    ];
    (headers, content).into_response()
}

/// Writes the filters as the part of a link after the path, or "" without any.
fn write_query(filter: &MessageFilter, before_id: Option<i64>) -> String {
    let mut fields: Vec<String> = Vec::new();
    if let Some(search) = &filter.search {
        fields.push(format!("search={}", helper::percent_encode(search)));
    }
    if let Some(recipient) = &filter.recipient {
        fields.push(format!("recipient={}", helper::percent_encode(recipient)));
    }
    if let Some(is_read) = filter.is_read {
        fields.push(format!("is_read={is_read}"));
    }
    if let Some(before_id) = before_id {
        fields.push(format!("before_id={before_id}"));
    }
    if fields.is_empty() {
        return String::new();
    }
    format!("?{}", fields.join("&"))
}
