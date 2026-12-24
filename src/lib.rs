//! Mailbox receives every test email over SMTP and keeps it in SQLite. Nothing
//! is ever sent on to a real address.
//!
//! `main.rs` is the program. Everything else is in this library, so that the
//! tests in `tests/` can use it too. Each `mod` line is one folder or file, as
//! a package is in Go.

pub mod build;
pub mod config;
pub mod controllers;
pub mod helper;
pub mod middlewares;
pub mod migrations;
pub mod models;
pub mod repositories;
pub mod router;
pub mod sanitizers;
pub mod services;
