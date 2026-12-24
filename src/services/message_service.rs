use anyhow::Context;
use tokio::sync::broadcast;

use crate::config::Database;
use crate::helper;
use crate::models::{
    AppError, AppResult, AttachmentContent, Event, Message, MessageDetail, MessageFilter, Page,
    ReceivedEmail, UpdateMessage,
};
use crate::repositories::MessageRepository;

// an open page that is this many events behind misses some
const EVENT_CAPACITY: usize = 1000;

/// Saves, finds and deletes messages, and tells the open pages about it.
#[derive(Clone)]
pub struct MessageService {
    database: Database,
    message_repository: MessageRepository,
    max_messages: u32,
    // A broadcast channel: unlike a Go channel, every receiver gets every event.
    events: broadcast::Sender<Event>,
}

impl MessageService {
    pub fn new(
        database: Database,
        message_repository: MessageRepository,
        max_messages: u32,
    ) -> MessageService {
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        MessageService {
            database,
            message_repository,
            max_messages,
            events,
        }
    }

    /// Saves an email that came in, and deletes the oldest ones when there are
    /// too many. Returns its ID.
    pub async fn receive_email(&self, email: ReceivedEmail) -> AppResult<i64> {
        let request = helper::read_email(email);

        // A transaction that is dropped without commit() is rolled back, so an
        // early return through `?` needs no defer tx.Rollback().
        let mut tx = self.database.write.begin().await.context("begin")?;
        let id = self
            .message_repository
            .create_message(&mut tx, &request)
            .await?;
        self.message_repository
            .delete_oldest_messages(&mut tx, self.max_messages)
            .await?;
        tx.commit().await.context("commit a new message")?;

        self.send_event(Event::MessageCreated { id });
        Ok(id)
    }

    /// Returns one page of the messages, newest first.
    pub async fn find_messages(&self, filter: &MessageFilter) -> AppResult<Page<Message>> {
        let limit = filter.limit;

        let mut connection = self.database.read.acquire().await.context("connect")?;
        let mut messages = self
            .message_repository
            .find_messages(&mut connection, filter)
            .await?;

        let mut next_before_id = None;
        if messages.len() as i64 > limit {
            messages.truncate(limit as usize);
            if let Some(last) = messages.last() {
                next_before_id = Some(last.id);
            }
        }
        Ok(Page {
            rows: messages,
            next_before_id,
        })
    }

    /// Returns one message with its contents. This doesn't mark it as read.
    pub async fn find_message(&self, id: i64) -> AppResult<MessageDetail> {
        let mut connection = self.database.read.acquire().await.context("connect")?;
        let message = self
            .message_repository
            .find_message(&mut connection, id)
            .await?;
        let content = self
            .message_repository
            .find_source(&mut connection, id)
            .await?;
        Ok(helper::read_detail(message, &content))
    }

    /// Returns the HTML of a message for a browser, with its own images in it.
    pub async fn find_html(&self, id: i64) -> AppResult<String> {
        let content = self.find_source(id).await?;
        Ok(helper::read_html(&content))
    }

    pub async fn count_unread_messages(&self) -> AppResult<i64> {
        let mut connection = self.database.read.acquire().await.context("connect")?;
        self.message_repository
            .count_unread_messages(&mut connection)
            .await
    }

    /// Returns the email exactly as it arrived.
    pub async fn find_source(&self, id: i64) -> AppResult<Vec<u8>> {
        let mut connection = self.database.read.acquire().await.context("connect")?;
        self.message_repository
            .find_source(&mut connection, id)
            .await
    }

    pub async fn find_attachment(&self, id: i64, number: usize) -> AppResult<AttachmentContent> {
        let content = self.find_source(id).await?;
        match helper::read_attachment(&content, number) {
            Some(attachment) => Ok(attachment),
            None => Err(AppError::attachment_not_found()),
        }
    }

    /// Marks a message as read or unread.
    pub async fn update_message(&self, id: i64, request: UpdateMessage) -> AppResult<Message> {
        let mut tx = self.database.write.begin().await.context("begin")?;
        let mut message = self.message_repository.find_message(&mut tx, id).await?;
        if message.is_read == request.is_read {
            return Ok(message); // nothing changes
        }
        self.message_repository
            .update_is_read(&mut tx, id, request.is_read)
            .await?;
        tx.commit().await.context("commit an updated message")?;

        message.is_read = request.is_read;
        self.send_event(Event::MessageUpdated { id });
        Ok(message)
    }

    pub async fn delete_message(&self, id: i64) -> AppResult<()> {
        let mut tx = self.database.write.begin().await.context("begin")?;
        // answers "message not found" when there is none
        self.message_repository.find_message(&mut tx, id).await?;
        self.message_repository.delete_message(&mut tx, id).await?;
        tx.commit().await.context("commit a deleted message")?;

        self.send_event(Event::MessageDeleted { id });
        Ok(())
    }

    pub async fn delete_messages(&self) -> AppResult<()> {
        let mut tx = self.database.write.begin().await.context("begin")?;
        self.message_repository.delete_messages(&mut tx).await?;
        tx.commit().await.context("commit all deleted messages")?;

        self.send_event(Event::MessagesDeleted);
        Ok(())
    }

    /// Returns a receiver of all events from now on.
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    fn send_event(&self, event: Event) {
        // fails only when no page is open, which is fine
        let _ = self.events.send(event);
    }
}
