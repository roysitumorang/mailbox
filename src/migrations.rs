//! Changes the database schema, one file in `migrations/` per version. The name
//! of a file is its version and its description, such as
//! `1798073972000000000_add_language_to_users.sql`.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use chrono::Utc;
use sqlx::SqlitePool;
use sqlx::migrate::Migrator;

/// Says whether a migration ran.
#[derive(Debug, PartialEq)]
pub struct Status {
    /// The time the file was created, in nanoseconds since 1970.
    pub version: i64,
    /// What the migration does.
    pub description: String,
    pub is_up: bool,
    /// False when it ran, but this version of mailbox doesn't have it.
    pub has_file: bool,
}

/// Returns the migrations. `migrate!` puts the files inside the program, as
/// go:embed does, and reads the version and description from their names.
fn migrator() -> Migrator {
    let mut migrator = sqlx::migrate!();
    // the database may know a migration of another branch
    migrator.set_ignore_missing(true);
    migrator
}

/// Runs the migrations that didn't run yet in version order, also those older
/// than the last one that ran. SQLx remembers them in its table
/// `_sqlx_migrations`, with their description and time.
pub async fn migrate(db: &SqlitePool) -> anyhow::Result<()> {
    migrator().run(db).await.context("migrate the database")
}

/// Returns every migration in version order, and whether it ran. It changes no
/// table.
pub async fn find_statuses(db: &SqlitePool) -> anyhow::Result<Vec<Status>> {
    let mut statuses: Vec<Status> = Vec::new();
    for migration in migrator().iter() {
        statuses.push(Status {
            version: migration.version,
            description: migration.description.to_string(),
            is_up: false,
            has_file: true,
        });
    }

    let has_table: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE name = '_sqlx_migrations')",
    )
    .fetch_one(db)
    .await
    .context("look for the table of migrations")?;
    if !has_table {
        return Ok(statuses);
    }

    // a tuple is enough for a row of two columns
    let done: Vec<(i64, String)> =
        sqlx::query_as("SELECT version, description FROM _sqlx_migrations WHERE success")
            .fetch_all(db)
            .await
            .context("find the migrations that ran")?;
    for (version, description) in done {
        // iter_mut lends the statuses so that they can be changed
        match statuses.iter_mut().find(|status| status.version == version) {
            Some(status) => status.is_up = true,
            None => statuses.push(Status {
                version,
                description,
                is_up: true,
                has_file: false,
            }),
        }
    }
    statuses.sort_by_key(|status| status.version);
    Ok(statuses)
}

/// Writes an empty migration to `folder` and returns its path. The name says
/// what the migration does, such as `add_language_to_users`.
pub fn create_file(folder: &Path, name: &str) -> anyhow::Result<PathBuf> {
    // lowercase words joined by underscores
    let lowercase = name.to_ascii_lowercase();
    let mut words: Vec<&str> = Vec::new();
    for word in lowercase.split(|character: char| !character.is_ascii_alphanumeric()) {
        if !word.is_empty() {
            words.push(word);
        }
    }
    if words.is_empty() {
        bail!("a migration needs a name, such as: make migration name=add_language_to_users");
    }

    let version = Utc::now()
        .timestamp_nanos_opt()
        .context("the clock is after the year 2262")?;
    let path = folder.join(format!("{version}_{}.sql", words.join("_")));
    fs::write(&path, format!("-- {}\n", words.join(" ")))
        .with_context(|| format!("write {}", path.display()))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every migration has a version of its own, in nanoseconds, and a
    /// description.
    #[test]
    fn names_say_enough() {
        let mut last_version = 1_767_225_600_000_000_000; // the start of 2026
        for migration in migrator().iter() {
            assert!(
                migration.version > last_version,
                "version {} is used twice or isn't in nanoseconds; use make migration",
                migration.version
            );
            last_version = migration.version;
            assert!(
                !migration.description.trim().is_empty(),
                "migration {} has no description",
                migration.version
            );
        }
    }

    #[test]
    fn creates_files() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["", " _ "] {
            assert!(create_file(folder.path(), name).is_err(), "{name:?}");
        }
        for name in ["add_language_to_users", "Add language to users"] {
            let path = create_file(folder.path(), name).unwrap();
            let file = path.file_name().unwrap().to_str().unwrap();
            let (version, slug) = file.split_once('_').unwrap();
            assert_eq!(version.len(), 19);
            assert_eq!(slug, "add_language_to_users.sql");
        }
    }

    #[tokio::test]
    async fn runs_what_is_missing() {
        let folder = tempfile::tempdir().unwrap();
        let database = crate::config::Database::new(&folder.path().join("test.db"))
            .await
            .unwrap();
        let db = &database.write;

        let statuses = find_statuses(db).await.unwrap();
        assert_eq!(statuses[0].description, "create messages");
        assert!(statuses.iter().all(|status| !status.is_up));

        migrate(db).await.unwrap();
        // a migration of another branch ran as well
        sqlx::query(
            "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
            VALUES (1, 'other branch', TRUE, x'', 0)",
        )
        .execute(db)
        .await
        .unwrap();
        migrate(db).await.unwrap();

        let statuses = find_statuses(db).await.unwrap();
        assert!(statuses.iter().all(|status| status.is_up));
        assert_eq!(statuses[0].description, "other branch");
        assert!(!statuses[0].has_file);
        assert!(statuses[1].has_file);
    }
}
