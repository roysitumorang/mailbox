//! Handles the requests under `/v1` and the emails that come in over SMTP.

mod email_controller;
mod event_controller;
mod message_controller;

pub use email_controller::EmailController;
pub use event_controller::EventController;
pub use message_controller::MessageController;
