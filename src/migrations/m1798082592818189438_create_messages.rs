use anyhow::Context;
use sqlx::SqliteConnection;

use super::Migration;

pub fn migration() -> Migration {
    Migration {
        version: 1798082592818189438,
        description: "create messages",
        up: |connection| Box::pin(up(connection)),
    }
}

async fn up(connection: &mut SqliteConnection) -> anyhow::Result<()> {
    sqlx::query(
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
        ",
    )
    .execute(&mut *connection)
    .await
    .context("create messages")?;
    Ok(())
}
