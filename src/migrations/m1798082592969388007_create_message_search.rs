use anyhow::Context;
use sqlx::SqliteConnection;

use super::Migration;

pub fn migration() -> Migration {
    Migration {
        version: 1798082592969388007,
        description: "create message search",
        up: |connection| Box::pin(up(connection)),
    }
}

async fn up(connection: &mut SqliteConnection) -> anyhow::Result<()> {
    sqlx::query(
        "
        -- The full-text index. Its rowid is the ID of the message. The tokenizer trigram finds any
        -- part of a word, from 3 characters. A virtual table can't have a foreign key,
        -- so the repository deletes from it.
        CREATE VIRTUAL TABLE message_search USING fts5 (content, tokenize = 'trigram');
        ",
    )
    .execute(&mut *connection)
    .await
    .context("create message search")?;
    Ok(())
}
