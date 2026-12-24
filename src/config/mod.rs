//! Reads the environment and opens the database. No other module reads the
//! environment.

mod app;
mod database;
mod env;

// `pub use` lets others write `config::App` instead of `config::app::App`.
pub use app::{App, Credentials};
pub use database::Database;
