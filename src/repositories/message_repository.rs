use std::collections::HashMap;

use anyhow::Context;
use sqlx::SqliteConnection;

use crate::models::{AppError, AppResult, Message, MessageFilter, NewMessage, Recipient};

/// Reads and writes the messages. Every function gets its connection from the
/// service, so that several of them can share one transaction.
// `&mut` lends the connection: the function may use and change it, and the
// caller gets it back afterwards.
#[derive(Clone)]
pub struct MessageRepository;

impl MessageRepository {
    /// Saves an email with its recipients, source and search text, and returns
    /// its ID.
    pub async fn create_message(
        &self,
        connection: &mut SqliteConnection,
        request: &NewMessage,
    ) -> AppResult<i64> {
        // query_scalar reads one column of one row
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO messages (
                header_message_id,
                sender_name,
                sender_email,
                subject,
                snippet,
                byte_size,
                attachment_count,
                is_read,
                created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8)
            RETURNING id",
        )
        .bind(&request.header_message_id)
        .bind(&request.sender_name)
        .bind(&request.sender_email)
        .bind(&request.subject)
        .bind(&request.snippet)
        .bind(request.byte_size)
        .bind(request.attachment_count)
        .bind(request.created_at)
        // &mut * lends the connection on, so that it can be used again below
        .fetch_one(&mut *connection)
        .await
        .context("create a message")?;

        for recipient in &request.recipients {
            sqlx::query(
                "INSERT INTO message_recipients (
                    message_id,
                    kind,
                    name,
                    email
                ) VALUES (?1, ?2, ?3, ?4)",
            )
            .bind(id)
            .bind(recipient.kind)
            .bind(&recipient.name)
            .bind(&recipient.email)
            .execute(&mut *connection)
            .await
            .context("create a recipient")?;
        }

        sqlx::query("INSERT INTO message_sources (message_id, content) VALUES (?1, ?2)")
            .bind(id)
            .bind(&request.content)
            .execute(&mut *connection)
            .await
            .context("create the source of a message")?;

        sqlx::query("INSERT INTO message_search (rowid, content) VALUES (?1, ?2)")
            .bind(id)
            .bind(&request.search)
            .execute(&mut *connection)
            .await
            .context("create the search text of a message")?;
        Ok(id)
    }

    /// Returns the messages that match, newest first: at most one
    /// more than `limit`. The extra one only tells that a next page exists.
    pub async fn find_messages(
        &self,
        connection: &mut SqliteConnection,
        filter: &MessageFilter,
    ) -> AppResult<Vec<Message>> {
        // The search text goes between quotes, which makes it one phrase instead
        // of a search with operators. A quote inside is written twice.
        let mut phrase = None;
        if let Some(search) = &filter.search {
            phrase = Some(format!("\"{}\"", search.replace('"', "\"\"")));
        }

        // a filter that is None becomes NULL, and then its line is always true
        let mut messages: Vec<Message> = sqlx::query_as(
            "SELECT
                m.id,
                m.header_message_id,
                m.sender_name,
                m.sender_email,
                m.subject,
                m.snippet,
                m.byte_size,
                m.attachment_count,
                m.is_read,
                m.created_at
            FROM messages m
            WHERE (?1 IS NULL OR m.id < ?1)
                AND (?2 IS NULL OR m.is_read = ?2)
                AND (?3 IS NULL OR m.id IN (
                    SELECT r.message_id
                    FROM message_recipients r
                    WHERE lower(r.email) = ?3
                ))
                AND (?4 IS NULL OR m.id IN (
                    SELECT s.rowid
                    FROM message_search s
                    WHERE s.content MATCH ?4
                ))
            ORDER BY m.id DESC
            LIMIT ?5",
        )
        .bind(filter.before_id)
        .bind(filter.is_read)
        .bind(&filter.recipient)
        .bind(phrase)
        .bind(filter.limit + 1)
        .fetch_all(&mut *connection)
        .await
        .context("find messages")?;

        self.load_recipients(connection, &mut messages).await?;
        Ok(messages)
    }

    pub async fn count_unread_messages(&self, connection: &mut SqliteConnection) -> AppResult<i64> {
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM messages WHERE is_read = 0")
            .fetch_one(&mut *connection)
            .await
            .context("count unread messages")?;
        Ok(count)
    }

    /// Returns the message, or the error "message not found".
    pub async fn find_message(
        &self,
        connection: &mut SqliteConnection,
        id: i64,
    ) -> AppResult<Message> {
        let message: Option<Message> = sqlx::query_as(
            "SELECT
                m.id,
                m.header_message_id,
                m.sender_name,
                m.sender_email,
                m.subject,
                m.snippet,
                m.byte_size,
                m.attachment_count,
                m.is_read,
                m.created_at
            FROM messages m
            WHERE m.id = ?1",
        )
        .bind(id)
        .fetch_optional(&mut *connection)
        .await
        .context("find a message")?;

        let Some(message) = message else {
            return Err(AppError::message_not_found());
        };
        let mut messages = vec![message];
        self.load_recipients(connection, &mut messages).await?;
        Ok(messages.remove(0))
    }

    /// Returns the email as it arrived, or the error "message not found".
    pub async fn find_source(
        &self,
        connection: &mut SqliteConnection,
        id: i64,
    ) -> AppResult<Vec<u8>> {
        let content: Option<Vec<u8>> =
            sqlx::query_scalar("SELECT content FROM message_sources WHERE message_id = ?1")
                .bind(id)
                .fetch_optional(&mut *connection)
                .await
                .context("find the source of a message")?;
        match content {
            Some(content) => Ok(content),
            None => Err(AppError::message_not_found()),
        }
    }

    /// Fills the recipients of the messages with one query for all of them.
    async fn load_recipients(
        &self,
        connection: &mut SqliteConnection,
        messages: &mut [Message],
    ) -> AppResult<()> {
        // SQLite has no arrays, so the IDs travel as JSON: [3,2,1]
        let mut ids: Vec<i64> = Vec::new();
        for message in messages.iter() {
            ids.push(message.id);
        }
        let ids = serde_json::to_string(&ids).context("write the IDs of the messages")?;

        let recipients: Vec<Recipient> = sqlx::query_as(
            "SELECT
                r.message_id,
                r.kind,
                r.name,
                r.email
            FROM message_recipients r
            WHERE r.message_id IN (SELECT value FROM json_each(?1))
            ORDER BY r.id",
        )
        .bind(ids)
        .fetch_all(&mut *connection)
        .await
        .context("find recipients")?;

        let mut by_message: HashMap<i64, Vec<Recipient>> = HashMap::new();
        for recipient in recipients {
            by_message
                .entry(recipient.message_id)
                .or_default()
                .push(recipient);
        }
        for message in messages {
            if let Some(recipients) = by_message.remove(&message.id) {
                message.recipients = recipients;
            }
        }
        Ok(())
    }

    pub async fn update_is_read(
        &self,
        connection: &mut SqliteConnection,
        id: i64,
        is_read: bool,
    ) -> AppResult<()> {
        sqlx::query("UPDATE messages SET is_read = ?2 WHERE id = ?1")
            .bind(id)
            .bind(is_read)
            .execute(&mut *connection)
            .await
            .context("update a message")?;
        Ok(())
    }

    /// Deletes a message. Its recipients and source go by themselves, through
    /// ON DELETE CASCADE.
    pub async fn delete_message(
        &self,
        connection: &mut SqliteConnection,
        id: i64,
    ) -> AppResult<()> {
        sqlx::query("DELETE FROM message_search WHERE rowid = ?1")
            .bind(id)
            .execute(&mut *connection)
            .await
            .context("delete the search text of a message")?;
        sqlx::query("DELETE FROM messages WHERE id = ?1")
            .bind(id)
            .execute(&mut *connection)
            .await
            .context("delete a message")?;
        Ok(())
    }

    pub async fn delete_messages(&self, connection: &mut SqliteConnection) -> AppResult<()> {
        sqlx::query("DELETE FROM message_search")
            .execute(&mut *connection)
            .await
            .context("delete all search texts")?;
        sqlx::query("DELETE FROM messages")
            .execute(&mut *connection)
            .await
            .context("delete all messages")?;
        Ok(())
    }

    /// Deletes all messages except the newest `keep`.
    pub async fn delete_oldest_messages(
        &self,
        connection: &mut SqliteConnection,
        keep: u32,
    ) -> AppResult<()> {
        // the newest message that has to go; None while there are fewer
        let last_id: Option<i64> =
            sqlx::query_scalar("SELECT id FROM messages ORDER BY id DESC LIMIT 1 OFFSET ?1")
                .bind(keep)
                .fetch_optional(&mut *connection)
                .await
                .context("find the oldest messages")?;
        let Some(last_id) = last_id else {
            return Ok(());
        };

        sqlx::query("DELETE FROM message_search WHERE rowid <= ?1")
            .bind(last_id)
            .execute(&mut *connection)
            .await
            .context("delete the oldest search texts")?;
        sqlx::query("DELETE FROM messages WHERE id <= ?1")
            .bind(last_id)
            .execute(&mut *connection)
            .await
            .context("delete the oldest messages")?;
        Ok(())
    }
}
