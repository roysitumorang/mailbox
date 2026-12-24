use chrono::{DateTime, Utc};
use serde::{Serialize, Serializer};

use crate::helper::{serialize_id, serialize_timestamp};

/// One email, as the list shows it.
// FromRow fills the fields from the columns with the same names. Serialize
// writes the struct as JSON.
#[derive(Clone, Debug, sqlx::FromRow, Serialize)]
pub struct Message {
    #[serde(serialize_with = "serialize_id")]
    pub id: i64,
    pub header_message_id: String,
    pub sender_name: String,
    pub sender_email: String,
    /// Comes from its own table.
    #[sqlx(skip)]
    pub recipients: Vec<Recipient>,
    pub subject: String,
    pub snippet: String,
    pub byte_size: i64,
    pub attachment_count: i64,
    pub is_read: bool,
    #[serde(serialize_with = "serialize_timestamp")]
    pub created_at: DateTime<Utc>,
}

/// How an email is addressed to a recipient. The numbers are the ones in the
/// database and the API.
#[derive(Clone, Copy, Debug, PartialEq, sqlx::Type)]
#[repr(i64)]
pub enum RecipientKind {
    To = 0,
    Cc = 1,
    /// Received the email, but isn't in its headers.
    Bcc = 2,
}

impl Serialize for RecipientKind {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_i64(*self as i64)
    }
}

#[derive(Clone, Debug, PartialEq, sqlx::FromRow, Serialize)]
pub struct Recipient {
    #[serde(skip)]
    pub message_id: i64,
    pub kind: RecipientKind,
    pub name: String,
    pub email: String,
}

/// An email as it came in over SMTP.
#[derive(Debug)]
pub struct ReceivedEmail {
    /// Who sent it according to SMTP. The From header can say something else.
    pub sender: String,
    /// Who gets it according to SMTP, those in Bcc included.
    pub recipients: Vec<String>,
    pub content: Vec<u8>,
}

/// An email to save.
#[derive(Debug)]
pub struct NewMessage {
    pub header_message_id: String,
    pub sender_name: String,
    pub sender_email: String,
    pub recipients: Vec<Recipient>,
    pub subject: String,
    pub snippet: String,
    pub byte_size: i64,
    pub attachment_count: i64,
    pub created_at: DateTime<Utc>,
    /// Everything that the search looks through.
    pub search: String,
    pub content: Vec<u8>,
}

/// What an email must match. `None` means any.
#[derive(Debug, Default)]
pub struct MessageFilter {
    pub before_id: Option<i64>,
    pub limit: i64,
    pub is_read: Option<bool>,
    /// The whole address, in lowercase.
    pub recipient: Option<String>,
    /// Some text of at least 3 characters.
    pub search: Option<String>,
}

#[derive(Debug, PartialEq)]
pub struct UpdateMessage {
    pub is_read: bool,
}

/// One email with its contents.
#[derive(Debug, Serialize)]
pub struct MessageDetail {
    // the fields of Message come beside the others, as with embedding in Go
    #[serde(flatten)]
    pub message: Message,
    pub text: String,
    /// Empty when the email has only text.
    pub html: String,
    pub headers: Vec<Header>,
    pub attachments: Vec<Attachment>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Header {
    pub name: String,
    pub value: String,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Attachment {
    /// Its place in the email, from 1.
    pub number: usize,
    pub filename: String,
    pub content_type: String,
    pub byte_size: usize,
    /// The HTML shows an image with `<img src="cid:...">`. Empty without one.
    pub content_id: String,
}

#[derive(Debug)]
pub struct AttachmentContent {
    pub attachment: Attachment,
    pub content: Vec<u8>,
}
