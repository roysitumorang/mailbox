use tracing_subscriber::EnvFilter;

/// Writes the logs as JSON to stdout, from the given level: debug, info, warn or
/// error (anything else means info).
pub fn init_logger(level: &str) {
    let level = match level {
        "debug" | "info" | "warn" | "error" => level,
        _ => "info",
    };
    // the libraries only log from warn, or debug would show every SQL statement
    let filter = EnvFilter::new(format!("warn,mailbox={level}"));
    tracing_subscriber::fmt()
        .json()
        .flatten_event(true)
        .with_current_span(true)
        .with_span_list(false)
        .with_env_filter(filter)
        .init();
}
