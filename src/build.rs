//! What this build is.

pub const APP_NAME: &str = "mailbox";

/// The version in `Cargo.toml`. `env!` reads the environment of the compiler,
/// not of the running program.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The Git commit, which `make build` passes on. `option_env!` gives `None`
/// after a plain `cargo build`.
pub const COMMIT: Option<&str> = option_env!("BUILD_COMMIT");

/// What `mailbox --version` prints.
pub fn version() -> String {
    match COMMIT {
        Some(commit) => format!("{VERSION}\nCommit: {commit}"),
        None => VERSION.to_string(),
    }
}
