//! One SMTP connection. SMTP is a conversation in lines of text:
//!
//! ```text
//! server: 220 mailbox ready
//! client: EHLO app
//! server: 250 ...                      what this server can do
//! client: MAIL FROM:<no-reply@example.com>
//! server: 250 OK
//! client: RCPT TO:<buyer@example.com>  once per recipient
//! server: 250 OK
//! client: DATA
//! server: 354 ...
//! client: the email, then a line with only a dot
//! server: 250 OK, saved as 1
//! client: QUIT
//! ```

use std::io;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio_util::sync::CancellationToken;

use crate::controllers::v1::EmailController;
use crate::models::ReceivedEmail;

pub const MAX_EMAIL_SIZE: usize = 25 * 1024 * 1024;
const MAX_RECIPIENTS: usize = 1000;
const MAX_COMMAND_LENGTH: usize = 4096;
// how much of the email is read at once, when its lines are very long
const CHUNK_SIZE: u64 = 64 * 1024;
const TIMEOUT: Duration = Duration::from_secs(300);

/// What reading a command can give.
enum Line {
    Text(String),
    TooLong,
    /// The client closed the connection, was silent too long, or we stop.
    End,
}

/// What reading an email can give.
enum Data {
    Email(Vec<u8>),
    TooLarge,
    /// The connection ended in the middle of the email.
    End,
}

pub struct SmtpSession {
    reader: BufReader<OwnedReadHalf>,
    writer: OwnedWriteHalf,
    email_controller: EmailController,
    shutdown: CancellationToken,
    /// `None` until MAIL. An empty sender is allowed: bounces have none.
    sender: Option<String>,
    recipients: Vec<String>,
}

impl SmtpSession {
    pub fn new(
        stream: TcpStream,
        email_controller: EmailController,
        shutdown: CancellationToken,
    ) -> SmtpSession {
        // one half reads and the other writes, each with its own owner
        let (reader, writer) = stream.into_split();
        SmtpSession {
            reader: BufReader::new(reader),
            writer,
            email_controller,
            shutdown,
            sender: None,
            recipients: Vec::new(),
        }
    }

    /// Answers commands until the connection ends.
    pub async fn run(mut self) -> io::Result<()> {
        self.answer("220 mailbox ready").await?;
        loop {
            let line = match self.read_line().await? {
                Line::Text(line) => line,
                Line::TooLong => {
                    self.answer("500 the line is too long").await?;
                    return Ok(());
                }
                Line::End => {
                    // the client may be gone already, so errors don't matter
                    let _ = self.answer("421 closing the connection").await;
                    return Ok(());
                }
            };
            // "MAIL FROM:<a@example.com>" is the command MAIL and its argument
            let (command, argument) = match line.split_once(' ') {
                Some((command, argument)) => (command, argument.trim()),
                None => (line.as_str(), ""),
            };

            match command.to_ascii_uppercase().as_str() {
                "HELO" => {
                    self.reset();
                    self.answer("250 mailbox").await?;
                }
                "EHLO" => {
                    self.reset();
                    let answer = format!(
                        "250-mailbox\r\n\
                         250-PIPELINING\r\n\
                         250-8BITMIME\r\n\
                         250-SMTPUTF8\r\n\
                         250-AUTH PLAIN LOGIN\r\n\
                         250 SIZE {MAX_EMAIL_SIZE}"
                    );
                    self.answer(&answer).await?;
                }
                "AUTH" => self.authenticate(argument).await?,
                "MAIL" => self.set_sender(argument).await?,
                "RCPT" => self.add_recipient(argument).await?,
                "DATA" => {
                    if !self.receive_email().await? {
                        return Ok(());
                    }
                }
                "RSET" => {
                    self.reset();
                    self.answer("250 OK").await?;
                }
                "NOOP" => self.answer("250 OK").await?,
                "VRFY" => self.answer("252 every address is accepted").await?,
                "QUIT" => {
                    self.answer("221 bye").await?;
                    return Ok(());
                }
                // A web page can make a browser send a request to this port, with
                // SMTP commands in its body. This ends it at its first line.
                "GET" | "HEAD" | "POST" | "PUT" | "PATCH" | "DELETE" | "OPTIONS" | "CONNECT" => {
                    return Ok(());
                }
                _ => self.answer("500 unknown command").await?,
            }
        }
    }

    /// Accepts any user name and password.
    async fn authenticate(&mut self, argument: &str) -> io::Result<()> {
        let (method, first) = match argument.split_once(' ') {
            Some((method, first)) => (method, first.trim()),
            None => (argument, ""),
        };
        // The client can send its first answer together with the command. "334"
        // asks for the next one; the text is base64 for "Username:" and so on.
        let questions: Vec<&str> = match method.to_ascii_uppercase().as_str() {
            "PLAIN" if first.is_empty() => vec!["334 "],
            "PLAIN" => vec![],
            "LOGIN" if first.is_empty() => vec!["334 VXNlcm5hbWU6", "334 UGFzc3dvcmQ6"],
            "LOGIN" => vec!["334 UGFzc3dvcmQ6"],
            _ => return self.answer("504 use PLAIN or LOGIN").await,
        };
        for question in questions {
            self.answer(question).await?;
            match self.read_line().await? {
                Line::Text(line) if line == "*" => {
                    return self.answer("501 cancelled").await;
                }
                Line::Text(_) => {}
                Line::TooLong => return self.answer("500 the line is too long").await,
                // the loop in run() finds the end of the connection again
                Line::End => return Ok(()),
            }
        }
        self.answer("235 welcome").await
    }

    /// Handles `MAIL FROM:<address> SIZE=1234`.
    async fn set_sender(&mut self, argument: &str) -> io::Result<()> {
        if self.sender.is_some() {
            return self.answer("503 finish the last email first").await;
        }
        let Some((address, parameters)) = read_address(argument, "FROM:") else {
            return self.answer("501 use MAIL FROM:<address>").await;
        };
        for parameter in parameters.split_whitespace() {
            if let Some((name, value)) = parameter.split_once('=')
                && name.eq_ignore_ascii_case("SIZE")
                && let Ok(size) = value.parse::<u64>()
                && size > MAX_EMAIL_SIZE as u64
            {
                return self.answer("552 the email is larger than 25 MB").await;
            }
        }
        self.sender = Some(address);
        self.answer("250 OK").await
    }

    /// Handles `RCPT TO:<address>`.
    async fn add_recipient(&mut self, argument: &str) -> io::Result<()> {
        if self.sender.is_none() {
            return self.answer("503 send MAIL first").await;
        }
        let Some((address, _)) = read_address(argument, "TO:") else {
            return self.answer("501 use RCPT TO:<address>").await;
        };
        if address.is_empty() {
            return self.answer("501 the address is empty").await;
        }
        if self.recipients.len() == MAX_RECIPIENTS {
            return self.answer("452 too many recipients").await;
        }
        self.recipients.push(address);
        self.answer("250 OK").await
    }

    /// Handles DATA: reads the email and saves it. Returns false when the
    /// connection ended.
    async fn receive_email(&mut self) -> io::Result<bool> {
        if self.sender.is_none() || self.recipients.is_empty() {
            self.answer("503 send MAIL and RCPT first").await?;
            return Ok(true);
        }
        self.answer("354 end the email with a line that is only a dot")
            .await?;
        let content = match self.read_data().await? {
            Data::Email(content) => content,
            Data::TooLarge => {
                self.reset();
                self.answer("552 the email is larger than 25 MB").await?;
                return Ok(true);
            }
            Data::End => return Ok(false),
        };

        // take() moves the value out and leaves None, or an empty list, behind:
        // that also makes the session ready for the next email
        let email = ReceivedEmail {
            sender: self.sender.take().unwrap_or_default(),
            recipients: std::mem::take(&mut self.recipients),
            content,
        };
        match self.email_controller.receive(email).await {
            Ok(id) => {
                tracing::info!(id, "email received");
                self.answer(&format!("250 OK, saved as {id}")).await?;
            }
            Err(error) => {
                tracing::error!("receive an email: {error:#}");
                self.answer("451 the email could not be saved, try again later")
                    .await?;
            }
        }
        Ok(true)
    }

    fn reset(&mut self) {
        self.sender = None;
        self.recipients.clear();
    }

    /// Sends an answer and its line break.
    async fn answer(&mut self, text: &str) -> io::Result<()> {
        self.writer
            .write_all(format!("{text}\r\n").as_bytes())
            .await
    }

    /// Reads one command, without its line break.
    async fn read_line(&mut self) -> io::Result<Line> {
        let mut line: Vec<u8> = Vec::new();
        // take() stops after so many bytes, so that a client can't fill the memory
        let mut limited = (&mut self.reader).take(MAX_COMMAND_LENGTH as u64);
        let count = tokio::select! {
            result = tokio::time::timeout(TIMEOUT, limited.read_until(b'\n', &mut line)) => {
                match result {
                    Ok(count) => count?,
                    Err(_) => return Ok(Line::End), // silent for too long
                }
            }
            _ = self.shutdown.cancelled() => return Ok(Line::End),
        };
        if count == MAX_COMMAND_LENGTH && !line.ends_with(b"\n") {
            return Ok(Line::TooLong);
        }
        if !line.ends_with(b"\n") {
            return Ok(Line::End);
        }
        let text = String::from_utf8_lossy(&line);
        Ok(Line::Text(text.trim_end_matches(['\r', '\n']).to_string()))
    }

    /// Reads the email up to the line with only a dot. A too large one is read
    /// to its end as well, or the client would never see the answer.
    async fn read_data(&mut self) -> io::Result<Data> {
        let mut content: Vec<u8> = Vec::new();
        let mut too_large = false;
        // Only CR LF ends a line. Some servers also accept a single LF, which has
        // been used to hide a second email inside the first ("SMTP smuggling").
        let mut at_line_start = true;
        let mut ended_with_cr = false;

        loop {
            let mut chunk: Vec<u8> = Vec::new();
            let mut limited = (&mut self.reader).take(CHUNK_SIZE);
            let reading = limited.read_until(b'\n', &mut chunk);
            match tokio::time::timeout(TIMEOUT, reading).await {
                Ok(count) => {
                    if count? == 0 {
                        return Ok(Data::End);
                    }
                }
                Err(_) => return Ok(Data::End),
            }

            if at_line_start && chunk == b".\r\n" {
                break;
            }
            // the client doubles a dot at the start of a line, so one goes away
            let mut start = 0;
            if at_line_start && chunk.starts_with(b".") {
                start = 1;
            }
            at_line_start = chunk.ends_with(b"\r\n") || (ended_with_cr && chunk == b"\n");
            ended_with_cr = chunk.ends_with(b"\r");

            if content.len() + chunk.len() - start > MAX_EMAIL_SIZE {
                too_large = true;
                content = Vec::new(); // frees the memory
            }
            if !too_large {
                content.extend_from_slice(&chunk[start..]);
            }
        }

        if too_large {
            return Ok(Data::TooLarge);
        }
        Ok(Data::Email(content))
    }
}

/// Reads "FROM:<a@example.com> SIZE=10" into the address and the rest. `prefix`
/// is "FROM:" or "TO:".
fn read_address(argument: &str, prefix: &str) -> Option<(String, String)> {
    // get() gives None when the text is shorter, where [..n] would panic
    let start = argument.get(..prefix.len())?;
    if !start.eq_ignore_ascii_case(prefix) {
        return None;
    }
    let rest = argument[prefix.len()..].trim_start().strip_prefix('<')?;
    let (address, parameters) = rest.split_once('>')?;
    Some((address.trim().to_string(), parameters.to_string()))
}

#[cfg(test)]
mod tests {
    use super::read_address;

    #[test]
    fn reads_addresses() {
        let expected = Some(("a@example.com".to_string(), " SIZE=10".to_string()));
        assert_eq!(
            read_address("FROM:<a@example.com> SIZE=10", "FROM:"),
            expected
        );
        assert_eq!(
            read_address("from: <a@example.com> SIZE=10", "FROM:"),
            expected
        );

        let empty = Some((String::new(), String::new()));
        assert_eq!(read_address("FROM:<>", "FROM:"), empty);

        assert_eq!(read_address("FROM:a@example.com", "FROM:"), None);
        assert_eq!(read_address("TO:<a@example.com>", "FROM:"), None);
        assert_eq!(read_address("", "FROM:"), None);
        assert_eq!(read_address("FRÖ:<a@example.com>", "FROM:"), None);
    }
}
