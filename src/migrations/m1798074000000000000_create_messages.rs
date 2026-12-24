use anyhow::Context;
use sqlx::SqliteConnection;

use super::Migration;

pub fn migration() -> Migration {
    Migration {
        version: 1798074000000000000,
        description: "create messages",
        up: |connection| Box::pin(up(connection)),
    }
}

async fn up(connection: &mut SqliteConnection) -> anyhow::Result<()> {
    // raw_sql runs several statements at once
    sqlx::raw_sql(
        "
        -- AUTOINCREMENT: the ID of a deleted email is never used again
        CREATE TABLE messages (
            id                INTEGER PRIMARY KEY AUTOINCREMENT,
            -- the Message-ID header, which the sender chose
            header_message_id TEXT    NOT NULL,
            sender_name       TEXT    NOT NULL,
            sender_email      TEXT    NOT NULL,
            subject           TEXT    NOT NULL,
            -- the start of the text, for the list
            snippet           TEXT    NOT NULL,
            byte_size         INTEGER NOT NULL,
            attachment_count  INTEGER NOT NULL,
            is_read           INTEGER NOT NULL CHECK (is_read IN (0, 1)),
            created_at        TEXT    NOT NULL
        ) STRICT;

        CREATE TABLE message_recipients (
            id         INTEGER PRIMARY KEY,
            message_id INTEGER NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
            -- 0 to, 1 cc, 2 bcc
            kind       INTEGER NOT NULL CHECK (kind IN (0, 1, 2)),
            name       TEXT    NOT NULL,
            email      TEXT    NOT NULL
        ) STRICT;

        CREATE INDEX message_recipients_message_id_idx ON message_recipients (message_id);
        CREATE INDEX message_recipients_email_idx ON message_recipients (lower(email));

        -- in its own table, so that the list never reads the large contents
        CREATE TABLE message_sources (
            message_id INTEGER PRIMARY KEY REFERENCES messages (id) ON DELETE CASCADE,
            -- the email exactly as it arrived
            content    BLOB NOT NULL
        ) STRICT;

        -- The full-text index. Its rowid is the ID of the message. The tokenizer trigram finds any
        -- part of a word, from 3 characters. A virtual table can't have a foreign key,
        -- so the repository deletes from it.
        CREATE VIRTUAL TABLE message_search USING fts5 (content, tokenize = 'trigram');
        ",
    )
    .execute(&mut *connection)
    .await
    .context("create the tables of the messages")?;
    Ok(())
}
