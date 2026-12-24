use anyhow::Context;
use sqlx::SqliteConnection;

use super::Migration;

pub fn migration() -> Migration {
    Migration {
        version: 1798082592868551343,
        description: "create message recipients",
        up: |connection| Box::pin(up(connection)),
    }
}

async fn up(connection: &mut SqliteConnection) -> anyhow::Result<()> {
    // raw_sql runs several statements at once
    sqlx::raw_sql(
        "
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
        ",
    )
    .execute(&mut *connection)
    .await
    .context("create message recipients")?;
    Ok(())
}
