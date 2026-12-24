use crate::models::{AppResult, ReceivedEmail};
use crate::services::MessageService;

/// Handles the emails that the SMTP server receives.
#[derive(Clone)]
pub struct EmailController {
    message_service: MessageService,
}

impl EmailController {
    pub fn new(message_service: MessageService) -> EmailController {
        EmailController { message_service }
    }

    /// Saves an email and returns its ID.
    pub async fn receive(&self, email: ReceivedEmail) -> AppResult<i64> {
        self.message_service.receive_email(email).await
    }
}
