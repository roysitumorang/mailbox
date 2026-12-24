use anyhow::Context;
use sqlx::SqliteConnection;

use super::Migration;

pub fn migration() -> Migration {
    Migration {
        version: 1798082592918953712,
        description: "create message sources",
        up: |connection| Box::pin(up(connection)),
    }
}

async fn up(connection: &mut SqliteConnection) -> anyhow::Result<()> {
    sqlx::query(
        "
        -- in its own table, so that the list never reads the large contents
        CREATE TABLE message_sources (
            message_id INTEGER PRIMARY KEY REFERENCES messages (id) ON DELETE CASCADE,
            -- the email exactly as it arrived
            content    BLOB NOT NULL
        ) STRICT;
        ",
    )
    .execute(&mut *connection)
    .await
    .context("create message sources")?;
    Ok(())
}
