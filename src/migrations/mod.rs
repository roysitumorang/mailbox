//! Changes the database schema and its data, one file per version. `make
//! migration name=...` creates the file and adds it to the two lists below.

use std::fs;
use std::path::{Path, PathBuf};
use std::pin::Pin;

use anyhow::{Context, bail};
use chrono::Utc;
use sqlx::{SqliteConnection, SqlitePool};

// The name of a module can't start with a digit, so an "m" is in front.
mod m1798082592818189438_create_messages;
mod m1798082592868551343_create_message_recipients;
mod m1798082592918953712_create_message_sources;
mod m1798082592969388007_create_message_search;
// make migration adds a module above this line

/// Returns the migrations in any order.
fn migrations() -> Vec<Migration> {
    vec![
        m1798082592818189438_create_messages::migration(),
        m1798082592868551343_create_message_recipients::migration(),
        m1798082592918953712_create_message_sources::migration(),
        m1798082592969388007_create_message_search::migration(),
        // make migration adds a migration above this line
    ]
}

/// One step of the database.
pub struct Migration {
    /// The time the file was created, in nanoseconds since 1970. It is a fixed
    /// number, because the database remembers it.
    pub version: i64,
    /// What the step does. The name of the file has it too.
    pub description: &'static str,
    /// Runs the step: SQL, Rust code or both.
    pub up: Up,
}

/// A function that borrows the connection and answers later. Every async function
/// in Rust has a type of its own; `Box<dyn Future>` makes them one type, as an
/// interface does in Go, so that they fit in one list. `'a` says that the answer
/// can't outlive the borrowed connection.
pub type Up = for<'a> fn(
    &'a mut SqliteConnection,
) -> Pin<Box<dyn Future<Output = anyhow::Result<()>> + Send + 'a>>;

/// Says whether a migration ran.
#[derive(Debug, PartialEq)]
pub struct Status {
    pub version: i64,
    pub description: String,
    pub is_up: bool,
    /// False when it ran, but this version of mailbox doesn't have it.
    pub has_file: bool,
}

/// Runs the migrations that didn't run yet in version order, also those older
/// than the last one that ran. They share one transaction: when one fails, none
/// is applied.
pub async fn migrate(db: &SqlitePool) -> anyhow::Result<()> {
    run(db, migrations()).await
}

async fn run(db: &SqlitePool, mut migrations: Vec<Migration>) -> anyhow::Result<()> {
    migrations.sort_by_key(|migration| migration.version);

    // IMMEDIATE locks the file now, so that two programs that start together
    // migrate one after the other
    let mut tx = db
        .begin_with("BEGIN IMMEDIATE")
        .await
        .context("begin the migrations")?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS migrations (
            version     INTEGER PRIMARY KEY,
            description TEXT    NOT NULL,
            migrated_at TEXT    NOT NULL
        ) STRICT",
    )
    .execute(&mut *tx)
    .await
    .context("create the table of migrations")?;
    let done: Vec<i64> = sqlx::query_scalar("SELECT version FROM migrations")
        .fetch_all(&mut *tx)
        .await
        .context("find the migrations that ran")?;

    for migration in migrations {
        if done.contains(&migration.version) {
            continue;
        }
        // the field `up` is a function, and (migration.up)(...) calls it
        (migration.up)(&mut tx).await.with_context(|| {
            format!(
                "migration {} ({})",
                migration.version, migration.description
            )
        })?;
        sqlx::query(
            "INSERT INTO migrations (version, description, migrated_at) VALUES (?1, ?2, ?3)",
        )
        .bind(migration.version)
        .bind(migration.description)
        .bind(Utc::now())
        .execute(&mut *tx)
        .await
        .context("save a migration")?;
    }
    tx.commit().await.context("commit the migrations")
}

/// Returns every migration in version order, and whether it ran. It changes no
/// table.
pub async fn find_statuses(db: &SqlitePool) -> anyhow::Result<Vec<Status>> {
    let mut statuses: Vec<Status> = Vec::new();
    for migration in migrations() {
        statuses.push(Status {
            version: migration.version,
            description: migration.description.to_string(),
            is_up: false,
            has_file: true,
        });
    }

    let has_table: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'migrations')",
    )
    .fetch_one(db)
    .await
    .context("look for the table of migrations")?;
    let mut done: Vec<(i64, String)> = Vec::new();
    if has_table {
        // a tuple is enough for a row of two columns
        done = sqlx::query_as("SELECT version, description FROM migrations")
            .fetch_all(db)
            .await
            .context("find the migrations that ran")?;
    }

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

/// Writes an empty migration to `folder`, adds it to the lists in the `mod.rs`
/// there, and returns its path. The name says what the migration does, such as
/// `add_language_to_users`.
pub fn create_file(folder: &Path, name: &str) -> anyhow::Result<PathBuf> {
    let slug = slugify(name);
    if slug.is_empty() {
        bail!("a migration needs a name, such as: make migration name=add_language_to_users");
    }
    let version = Utc::now()
        .timestamp_nanos_opt()
        .context("the clock is after the year 2262")?;
    let module = format!("m{version}_{slug}");

    // the lists first: without their lines, nothing is written
    let lists = folder.join("mod.rs");
    let mut content =
        fs::read_to_string(&lists).with_context(|| format!("read {}", lists.display()))?;
    for (marker, line) in [
        (
            "// make migration adds a module above this line\n",
            format!("mod {module};\n"),
        ),
        (
            "        // make migration adds a migration above this line\n",
            format!("        {module}::migration(),\n"),
        ),
    ] {
        let Some(position) = content.find(marker) else {
            bail!("{} has no line {:?}", lists.display(), marker.trim());
        };
        content.insert_str(position, &line);
    }

    let path = folder.join(format!("{module}.rs"));
    // {{ and }} are single braces in the file
    let migration = format!(
        "use anyhow::Context;
use sqlx::SqliteConnection;

use super::Migration;

pub fn migration() -> Migration {{
    Migration {{
        version: {version},
        description: \"{description}\",
        up: |connection| Box::pin(up(connection)),
    }}
}}

async fn up(connection: &mut SqliteConnection) -> anyhow::Result<()> {{
    sqlx::query(\"\")
        .execute(&mut *connection)
        .await
        .context(\"{description}\")?;
    Ok(())
}}
",
        description = slug.replace('_', " ")
    );
    fs::write(&path, migration).with_context(|| format!("write {}", path.display()))?;
    fs::write(&lists, content).with_context(|| format!("write {}", lists.display()))?;
    Ok(path)
}

/// Returns the lowercase words of a description, joined by underscores.
fn slugify(description: &str) -> String {
    let lowercase = description.to_ascii_lowercase();
    let mut words: Vec<&str> = Vec::new();
    for word in lowercase.split(|character: char| !character.is_ascii_alphanumeric()) {
        if !word.is_empty() {
            words.push(word);
        }
    }
    words.join("_")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Database;

    /// Every migration has a version of its own, in nanoseconds, and a
    /// description. Its file is named after both, and no file is forgotten.
    #[test]
    fn files_match_the_list() {
        let mut expected: Vec<String> = Vec::new();
        let mut versions: Vec<i64> = Vec::new();
        for migration in migrations() {
            let version = migration.version;
            assert!(
                !slugify(migration.description).is_empty(),
                "migration {version} has no description"
            );
            assert!(
                !versions.contains(&version),
                "version {version} is used twice"
            );
            assert!(
                version > 1_767_225_600_000_000_000, // the start of 2026
                "version {version} isn't in nanoseconds; use make migration"
            );
            versions.push(version);
            expected.push(format!("m{version}_{}.rs", slugify(migration.description)));
        }

        let mut files: Vec<String> = Vec::new();
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/src/migrations");
        for entry in fs::read_dir(folder).unwrap() {
            let file = entry.unwrap().file_name().into_string().unwrap();
            if file != "mod.rs" {
                files.push(file);
            }
        }
        expected.sort();
        files.sort();
        assert_eq!(files, expected);
    }

    #[test]
    fn creates_files() {
        let folder = tempfile::tempdir().unwrap();
        let lists = folder.path().join("mod.rs");
        fs::write(&lists, include_str!("mod.rs")).unwrap();
        for name in ["", " _ "] {
            assert!(create_file(folder.path(), name).is_err(), "{name:?}");
        }
        for name in ["add_language_to_users", "Add \"language\" to users"] {
            let path = create_file(folder.path(), name).unwrap();
            let module = path.file_stem().unwrap().to_str().unwrap();
            let (version, slug) = module.split_once('_').unwrap();
            assert_eq!(version.len(), 20);
            assert_eq!(slug, "add_language_to_users");
            let content = fs::read_to_string(&lists).unwrap();
            assert!(content.contains(&format!("\nmod {module};\n")));
            assert!(content.contains(&format!("\n        {module}::migration(),\n")));
            let content = fs::read_to_string(&path).unwrap();
            assert!(content.contains(&format!("version: {},", &version[1..])));
            assert!(content.contains("description: \"add language to users\","));
        }
    }

    #[tokio::test]
    async fn runs_what_is_missing() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("test.db");
        let database = Database::new(&path).await.unwrap();
        let db = &database.write;

        let statuses = find_statuses(db).await.unwrap();
        assert_eq!(statuses[0].description, "create messages");
        assert!(statuses.iter().all(|status| !status.is_up));

        migrate(db).await.unwrap();
        // a migration of another branch ran as well
        sqlx::query("INSERT INTO migrations VALUES (1, 'other branch', '')")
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

    async fn create_names(connection: &mut SqliteConnection) -> anyhow::Result<()> {
        sqlx::raw_sql(
            "CREATE TABLE names (name TEXT); INSERT INTO names VALUES ('siti'), ('budi')",
        )
        .execute(&mut *connection)
        .await?;
        Ok(())
    }

    /// Changes the data with Rust code.
    async fn reverse_names(connection: &mut SqliteConnection) -> anyhow::Result<()> {
        let names: Vec<String> = sqlx::query_scalar("SELECT name FROM names")
            .fetch_all(&mut *connection)
            .await?;
        for name in names {
            let reversed: String = name.chars().rev().collect();
            sqlx::query("UPDATE names SET name = ?2 WHERE name = ?1")
                .bind(&name)
                .bind(&reversed)
                .execute(&mut *connection)
                .await?;
        }
        Ok(())
    }

    async fn fail(_: &mut SqliteConnection) -> anyhow::Result<()> {
        bail!("broken")
    }

    fn example(version: i64, up: Up) -> Migration {
        Migration {
            version,
            description: "example",
            up,
        }
    }

    #[tokio::test]
    async fn runs_rust_code_in_one_transaction() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("test.db");
        let database = Database::new(&path).await.unwrap();
        let db = &database.write;

        let broken = vec![
            example(1, |connection| Box::pin(create_names(connection))),
            example(2, |connection| Box::pin(fail(connection))),
        ];
        let error = run(db, broken).await.unwrap_err();
        assert_eq!(format!("{error:#}"), "migration 2 (example): broken");
        let tables: i64 = sqlx::query_scalar("SELECT count(*) FROM sqlite_master")
            .fetch_one(db)
            .await
            .unwrap();
        assert_eq!(tables, 0);

        // the list is in the wrong order, and 3 needs the table of 1
        let working = vec![
            example(3, |connection| Box::pin(reverse_names(connection))),
            example(1, |connection| Box::pin(create_names(connection))),
        ];
        run(db, working).await.unwrap();
        let names: Vec<String> = sqlx::query_scalar("SELECT name FROM names ORDER BY name")
            .fetch_all(db)
            .await
            .unwrap();
        assert_eq!(names, ["idub", "itis"]);
    }
}
