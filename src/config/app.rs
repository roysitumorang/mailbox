use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::bail;

use super::env::{optional_number, optional_port, optional_string};

/// The settings of the service.
// `derive` writes these two for us: Clone gives .clone(), and Debug lets {:?}
// print the struct.
#[derive(Clone, Debug)]
pub struct App {
    pub log_level: String,
    pub host: IpAddr,
    pub port_http: u16,
    pub port_smtp: u16,
    pub shutdown_timeout: Duration,
    pub db_path: PathBuf,
    /// The oldest emails above this number are deleted.
    pub max_messages: u32,
    /// `None` when no password is needed. Option is how Rust says that a value
    /// can be missing; there is no nil.
    pub credentials: Option<Credentials>,
}

/// What a client of the API must send.
#[derive(Clone)]
pub struct Credentials {
    pub username: String,
    pub password: String,
}

// Written by hand, so that the password can't end up in a log.
impl std::fmt::Debug for Credentials {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Credentials(hidden)")
    }
}

impl App {
    /// Reads the settings, and reports every invalid one at once.
    pub fn new() -> anyhow::Result<App> {
        let mut errors: Vec<String> = Vec::new();

        let mut host = IpAddr::V4(Ipv4Addr::LOCALHOST);
        match optional_string("HOST", "127.0.0.1").parse::<IpAddr>() {
            Ok(value) => host = value,
            Err(_) => errors.push("env HOST must be an IP address".to_string()),
        }
        let mut port_http = 0;
        match optional_port("PORT_HTTP", 8025) {
            Ok(value) => port_http = value,
            Err(error) => errors.push(error),
        }
        let mut port_smtp = 0;
        match optional_port("PORT_SMTP", 1025) {
            Ok(value) => port_smtp = value,
            Err(error) => errors.push(error),
        }
        let mut shutdown_seconds = 0;
        match optional_number("SHUTDOWN_TIMEOUT_SECONDS", 5) {
            Ok(value) => shutdown_seconds = value,
            Err(error) => errors.push(error),
        }
        let mut max_messages = 0;
        match optional_number("MAX_MESSAGES", 500) {
            Ok(value) => max_messages = value,
            Err(error) => errors.push(error),
        }
        let username = optional_string("AUTH_USERNAME", "");
        let password = optional_string("AUTH_PWD", "");
        let mut credentials = None;
        if !username.is_empty() && !password.is_empty() {
            credentials = Some(Credentials { username, password });
        } else if !username.is_empty() || !password.is_empty() {
            errors.push("env AUTH_USERNAME and AUTH_PWD go together".to_string());
        }

        if !errors.is_empty() {
            // bail! returns an error with this text
            bail!(errors.join("\n"));
        }
        Ok(App {
            log_level: optional_string("LOG_LEVEL", "info"),
            host,
            port_http,
            port_smtp,
            shutdown_timeout: Duration::from_secs(u64::from(shutdown_seconds)),
            db_path: PathBuf::from(optional_string("DB_PATH", "mailbox.db")),
            max_messages,
            credentials,
        })
    }
}
