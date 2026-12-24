use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context;
use clap::{Parser, Subcommand};
use mailbox::config::{App, Database};
use mailbox::router::Service;
use mailbox::{build, helper};
use tokio::signal::unix::{SignalKind, signal};
use tokio_util::sync::CancellationToken;

// `derive` lets a library write code for a struct. Here clap makes the command
// line out of the fields, and the `///` comments become the help texts.

/// Receives test emails and shows them.
#[derive(Parser)]
#[command(name = build::APP_NAME, version = build::version())]
struct Cli {
    /// Read the environment from this file [default: .env, if it exists]
    #[arg(long, global = true)]
    env_file: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

// An enum is one of several things. Go has no direct counterpart; the nearest
// is an interface with a type switch.
#[derive(Subcommand)]
enum Command {
    /// Migrate the database, then serve
    Run,
    /// Change the database
    Migration {
        #[command(subcommand)]
        command: MigrationCommand,
    },
}

#[derive(Subcommand)]
enum MigrationCommand {
    /// Run the pending migrations
    Run,
}

// Rust has no runtime of its own for async code. `#[tokio::main]` starts Tokio,
// which plays the part of the Go scheduler.
#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    if let Err(error) = execute(cli).await {
        // {:#} prints the error with its causes, as "a: b: c"
        eprintln!("{error:#}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

// `anyhow::Result<()>` is what `error` is in Go when a function returns nothing
// else: any error fits in it. `?` means "if err != nil { return err }".
async fn execute(cli: Cli) -> anyhow::Result<()> {
    load_env_file(cli.env_file)?;
    let app = App::new()?;
    helper::init_logger(&app.log_level);
    let database = Database::new(&app.db_path).await?;
    database.migrate().await?;

    match cli.command {
        Command::Migration {
            command: MigrationCommand::Run,
        } => {}
        Command::Run => {
            // the counterpart of a context.Context that ends with the signal
            let shutdown = CancellationToken::new();
            tokio::spawn(cancel_on_signal(shutdown.clone()));
            let service = Service::bind(app, database.clone(), shutdown).await?;
            service.run().await?;
        }
    }

    database.close().await;
    Ok(())
}

fn load_env_file(path: Option<PathBuf>) -> anyhow::Result<()> {
    match path {
        // the file was asked for by name, so it must exist
        Some(path) => {
            dotenvy::from_path(&path).with_context(|| format!("env file {}", path.display()))?;
        }
        None => match dotenvy::from_path(".env") {
            Ok(()) => {}
            Err(error) if error.not_found() => {}
            Err(error) => return Err(error).context("env file .env"),
        },
    }
    Ok(())
}

/// Ends `shutdown` at Ctrl+C or at the SIGTERM of `kill` and Docker.
async fn cancel_on_signal(shutdown: CancellationToken) {
    let mut terminate = signal(SignalKind::terminate()).expect("listen to SIGTERM");
    // select! waits for the first of several things, as select does in Go
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = terminate.recv() => {}
    }
    shutdown.cancel();
}
