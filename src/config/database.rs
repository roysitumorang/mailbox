use std::path::Path;
use std::time::Duration;

use anyhow::Context;
use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};

/// The two pools of connections to the SQLite file. SQLite has one writer at a
/// time, so the write pool has one connection, and a second write waits for it
/// instead of failing with "database is locked".
// Cloning is cheap: a pool is a pointer to shared data, as *pgxpool.Pool is.
#[derive(Clone)]
pub struct Database {
    pub write: SqlitePool,
    pub read: SqlitePool,
}

impl Database {
    /// Opens the file, and creates it when it doesn't exist.
    pub async fn new(path: &Path) -> anyhow::Result<Database> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            // SQLite checks foreign keys only when asked
            .foreign_keys(true)
            // WAL lets others read while one writes
            .journal_mode(SqliteJournalMode::Wal)
            // with WAL, a power cut can lose the last emails but not the file
            .synchronous(SqliteSynchronous::Normal)
            .busy_timeout(Duration::from_secs(5));

        let write = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options.clone())
            .await
            .with_context(|| format!("open the database {}", path.display()))?;
        let read = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(options.read_only(true).create_if_missing(false))
            .await
            .with_context(|| format!("open the database {} for reading", path.display()))?;
        Ok(Database { write, read })
    }

    /// Runs the pending migrations. `migrate!` puts the files of `migrations/`
    /// inside the program, as go:embed does.
    pub async fn migrate(&self) -> anyhow::Result<()> {
        sqlx::migrate!()
            .run(&self.write)
            .await
            .context("migrate the database")
    }

    pub async fn close(&self) {
        self.read.close().await;
        self.write.close().await;
    }
}
