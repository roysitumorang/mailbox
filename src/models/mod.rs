//! The entities, the filters and requests of the layers above and below, and
//! the errors meant for the client.

mod errors;
mod event_model;
mod message_model;
mod page;

pub use errors::{AppError, AppResult};
pub use event_model::Event;
pub use message_model::{
    Attachment, AttachmentContent, Header, Message, MessageDetail, MessageFilter, NewMessage,
    ReceivedEmail, Recipient, RecipientKind, UpdateMessage,
};
pub use page::{DEFAULT_LIMIT, MAX_LIMIT, Page};
