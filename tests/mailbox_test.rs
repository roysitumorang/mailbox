//! Starts the whole service on free ports, sends real emails over SMTP and
//! reads them through the API.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use lettre::message::header::ContentType;
use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart};
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use mailbox::config::{App, Credentials, Database};
use mailbox::migrations;
use mailbox::router::Service;
use reqwest::{Client, Response, StatusCode};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

/// A running service with its own empty database.
struct TestService {
    http_address: SocketAddr,
    smtp_address: SocketAddr,
    client: Client,
    shutdown: CancellationToken,
    running: JoinHandle<anyhow::Result<()>>,
    database: Database,
    // deletes the folder at the end of the test
    _folder: TempDir,
}

impl TestService {
    async fn start(max_messages: u32, credentials: Option<Credentials>) -> TestService {
        let folder = tempfile::tempdir().unwrap();
        let app = App {
            log_level: "info".to_string(),
            host: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port_http: 0,
            port_smtp: 0,
            shutdown_timeout: Duration::from_secs(5),
            db_path: folder.path().join("mailbox.db"),
            max_messages,
            credentials,
        };
        let database = Database::new(&app.db_path).await.unwrap();
        migrations::migrate(&database.write).await.unwrap();
        let shutdown = CancellationToken::new();
        let service = Service::bind(app, database.clone(), shutdown.clone())
            .await
            .unwrap();
        TestService {
            http_address: service.http_address,
            smtp_address: service.smtp_address,
            client: Client::new(),
            shutdown,
            running: tokio::spawn(service.run()),
            database,
            _folder: folder,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.http_address)
    }

    async fn get(&self, path: &str) -> Response {
        self.client.get(self.url(path)).send().await.unwrap()
    }

    /// Reads the data of an answer that must be 200.
    async fn data(&self, path: &str) -> Value {
        let response = self.get(path).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        let mut body: Value = response.json().await.unwrap();
        body["data"].take()
    }

    /// The subjects in a list.
    async fn subjects(&self, path: &str) -> Vec<String> {
        let data = self.data(path).await;
        let mut subjects = Vec::new();
        for row in data["rows"].as_array().unwrap() {
            subjects.push(row["subject"].as_str().unwrap().to_string());
        }
        subjects
    }

    async fn send(&self, message: Message) {
        let transport: AsyncSmtpTransport<Tokio1Executor> =
            AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous("127.0.0.1")
                .port(self.smtp_address.port())
                .build();
        transport.send(message).await.unwrap();
    }

    async fn send_text(&self, recipient: &str, subject: &str, text: &str) {
        let message = Message::builder()
            .from("Example <no-reply@example.com>".parse().unwrap())
            .to(recipient.parse().unwrap())
            .subject(subject)
            .body(text.to_string())
            .unwrap();
        self.send(message).await;
    }

    async fn smtp(&self) -> SmtpClient {
        let stream = TcpStream::connect(self.smtp_address).await.unwrap();
        let mut client = SmtpClient {
            stream: BufReader::new(stream),
        };
        assert_eq!(client.read().await, "220 mailbox ready");
        client
    }

    async fn count(&self, sql: &'static str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(&self.database.read)
            .await
            .unwrap()
    }
}

/// Speaks SMTP line by line, for what a normal client never does.
struct SmtpClient {
    stream: BufReader<TcpStream>,
}

impl SmtpClient {
    /// Returns the last line of an answer, or "" when the connection is closed.
    async fn read(&mut self) -> String {
        loop {
            let mut line = String::new();
            // a closed connection can also be an error, depending on the timing
            if self.stream.read_line(&mut line).await.unwrap_or(0) == 0 {
                return String::new();
            }
            // "250-..." has more lines after it, "250 ..." is the last one
            if line.as_bytes()[3] != b'-' {
                return line.trim_end().to_string();
            }
        }
    }

    async fn write(&mut self, text: &str) {
        self.stream.write_all(text.as_bytes()).await.unwrap();
    }

    async fn command(&mut self, text: &str) -> String {
        self.write(&format!("{text}\r\n")).await;
        self.read().await
    }

    async fn start_email(&mut self) {
        assert_eq!(self.command("MAIL FROM:<a@example.com>").await, "250 OK");
        assert_eq!(self.command("RCPT TO:<b@example.com>").await, "250 OK");
        assert!(self.command("DATA").await.starts_with("354 "));
    }
}

fn mailbox_of(text: &str) -> Mailbox {
    text.parse().unwrap()
}

#[tokio::test]
async fn shows_an_email_with_everything() {
    let service = TestService::start(500, None).await;
    let pdf = b"%PDF-1.7 \x00\x01\xff".to_vec();
    let message = Message::builder()
        .from(mailbox_of("Example <no-reply@example.com>"))
        .to(mailbox_of("Siti Åkesson <Siti@Example.com>"))
        .cc(mailbox_of("copy@example.com"))
        .bcc(mailbox_of("hidden@example.com"))
        .subject("Kode masuk – 482913")
        .multipart(
            MultiPart::mixed()
                .multipart(
                    MultiPart::alternative()
                        .singlepart(SinglePart::plain("Kode Anda\n  482913 ☕".to_string()))
                        .multipart(
                            MultiPart::related()
                                .singlepart(SinglePart::html(
                                    "<p>Kode <b>482913</b><img src=\"cid:logo\"></p>".to_string(),
                                ))
                                .singlepart(Attachment::new_inline("logo".to_string()).body(
                                    vec![1u8, 2, 3],
                                    ContentType::parse("image/png").unwrap(),
                                )),
                        ),
                )
                .singlepart(
                    Attachment::new("Laporan Q1 (é).pdf".to_string())
                        .body(pdf.clone(), ContentType::parse("application/pdf").unwrap()),
                ),
        )
        .unwrap();
    service.send(message).await;

    let list = service.data("/v1/messages").await;
    assert_eq!(list["rows"].as_array().unwrap().len(), 1);
    assert!(list.get("next_before_id").is_none());
    let row = &list["rows"][0];
    assert_eq!(row["id"], "1");
    assert_eq!(row["subject"], "Kode masuk – 482913");
    assert_eq!(row["sender_name"], "Example");
    assert_eq!(row["sender_email"], "no-reply@example.com");
    assert_eq!(row["snippet"], "Kode Anda 482913 ☕");
    assert_eq!(row["attachment_count"], 2);
    assert_eq!(row["is_read"], false);
    assert_eq!(row["created_at"].as_str().unwrap().len(), 27);
    assert_eq!(
        row["recipients"],
        json!([
            {"kind": 0, "name": "Siti Åkesson", "email": "Siti@Example.com"},
            {"kind": 1, "name": "", "email": "copy@example.com"},
            {"kind": 2, "name": "", "email": "hidden@example.com"},
        ])
    );

    let detail = service.data("/v1/messages/1").await;
    assert_eq!(detail["subject"], "Kode masuk – 482913");
    assert_eq!(
        detail["text"].as_str().unwrap().trim(),
        "Kode Anda\n  482913 ☕".replace('\n', "\r\n")
    );
    assert_eq!(
        detail["html"].as_str().unwrap().trim(),
        "<p>Kode <b>482913</b><img src=\"cid:logo\"></p>"
    );
    let subject = detail["headers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|header| header["name"] == "Subject")
        .unwrap();
    assert_eq!(subject["value"], "Kode masuk – 482913");
    assert_eq!(
        detail["attachments"],
        json!([
            {"number": 1, "filename": "attachment-1", "content_type": "image/png", "byte_size": 3, "content_id": "logo"},
            {"number": 2, "filename": "Laporan Q1 (é).pdf", "content_type": "application/pdf", "byte_size": pdf.len(), "content_id": ""},
        ])
    );

    let attachment = service.get("/v1/messages/1/attachments/2").await;
    assert_eq!(attachment.status(), StatusCode::OK);
    assert_eq!(attachment.headers()["content-type"], "application/pdf");
    assert_eq!(attachment.headers()["x-content-type-options"], "nosniff");
    assert_eq!(
        attachment.headers()["content-disposition"],
        "attachment; filename*=UTF-8''Laporan%20Q1%20%28%C3%A9%29.pdf"
    );
    assert_eq!(attachment.bytes().await.unwrap(), pdf);

    let source = service
        .get("/v1/messages/1/source")
        .await
        .text()
        .await
        .unwrap();
    assert!(source.contains("From: Example <no-reply@example.com>"));
    assert_eq!(row["byte_size"], source.len());
}

#[tokio::test]
async fn filters_and_pages() {
    let service = TestService::start(500, None).await;
    service
        .send_text("siti@example.com", "First", "reset \"your\" password 100%")
        .await;
    service
        .send_text("Budi@example.com", "Second", "quotation for RFQ 12")
        .await;
    service
        .send_text("siti@example.com", "Third", "Quotation\r\n accepted")
        .await;

    assert_eq!(
        service.subjects("/v1/messages").await,
        ["Third", "Second", "First"]
    );
    assert_eq!(
        service
            .subjects("/v1/messages?recipient=SITI@example.com")
            .await,
        ["Third", "First"]
    );
    assert_eq!(
        service
            .subjects("/v1/messages?recipient=budi@example.com")
            .await,
        ["Second"]
    );
    assert_eq!(
        service.subjects("/v1/messages?recipient=sit").await,
        [""; 0]
    );

    // any part of the text, in any case
    assert_eq!(
        service.subjects("/v1/messages?search=QUOTA").await,
        ["Third", "Second"]
    );
    assert_eq!(
        service
            .subjects("/v1/messages?search=quotation%20accep")
            .await,
        ["Third"]
    );
    assert_eq!(
        service.subjects("/v1/messages?search=FQ%2012").await,
        ["Second"]
    );
    assert_eq!(
        service.subjects("/v1/messages?search=budi@").await,
        ["Second"]
    );
    // characters that mean something in a full-text search
    assert_eq!(
        service
            .subjects("/v1/messages?search=%22your%22%20pass")
            .await,
        ["First"]
    );
    assert_eq!(
        service.subjects("/v1/messages?search=100%25").await,
        ["First"]
    );
    assert_eq!(
        service.subjects("/v1/messages?search=a%20OR%20b*").await,
        [""; 0]
    );

    let page = service.data("/v1/messages?limit=2").await;
    assert_eq!(page["next_before_id"], "2");
    assert_eq!(
        service.subjects("/v1/messages?limit=2&before_id=2").await,
        ["First"]
    );

    for path in [
        "/v1/messages?limit=0",
        "/v1/messages?limit=101",
        "/v1/messages?before_id=x",
        "/v1/messages?is_read=1",
        "/v1/messages?search=ab",
        "/v1/messages/x",
        "/v1/messages/1/attachments/0",
    ] {
        assert_eq!(
            service.get(path).await.status(),
            StatusCode::BAD_REQUEST,
            "{path}"
        );
    }
    for path in [
        "/v1/messages/9",
        "/v1/messages/9/source",
        "/v1/messages/1/attachments/1",
        "/v1/x",
    ] {
        assert_eq!(
            service.get(path).await.status(),
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
}

#[tokio::test]
async fn updates_and_deletes() {
    let service = TestService::start(500, None).await;
    for subject in ["First", "Second", "Third"] {
        service
            .send_text("siti@example.com", subject, "some text")
            .await;
    }

    let url = service.url("/v1/messages/2");
    let update = service
        .client
        .patch(&url)
        .body("{\"is_read\":true}")
        .send()
        .await
        .unwrap();
    assert_eq!(update.status(), StatusCode::OK);
    let body: Value = update.json().await.unwrap();
    assert_eq!(body["data"]["is_read"], true);
    assert_eq!(
        service.subjects("/v1/messages?is_read=true").await,
        ["Second"]
    );
    assert_eq!(
        service.subjects("/v1/messages?is_read=false").await,
        ["Third", "First"]
    );
    for body in ["", "{}", "{\"is_read\":1}", "[]"] {
        let update = service.client.patch(&url).body(body).send().await.unwrap();
        assert_eq!(update.status(), StatusCode::BAD_REQUEST, "{body}");
    }

    assert_eq!(
        service.client.delete(&url).send().await.unwrap().status(),
        StatusCode::OK
    );
    assert_eq!(
        service.client.delete(&url).send().await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        service.subjects("/v1/messages?search=some%20text").await,
        ["Third", "First"]
    );

    let all = service
        .client
        .delete(service.url("/v1/messages"))
        .send()
        .await
        .unwrap();
    assert_eq!(all.status(), StatusCode::OK);
    for sql in [
        "SELECT count(*) FROM messages",
        "SELECT count(*) FROM message_recipients",
        "SELECT count(*) FROM message_sources",
        "SELECT count(*) FROM message_search",
    ] {
        assert_eq!(service.count(sql).await, 0, "{sql}");
    }

    // an ID is never used again
    service
        .send_text("siti@example.com", "Fourth", "text")
        .await;
    assert_eq!(service.data("/v1/messages/4").await["subject"], "Fourth");
}

#[tokio::test]
async fn keeps_the_newest() {
    let service = TestService::start(2, None).await;
    for subject in ["First", "Second", "Third"] {
        service.send_text("siti@example.com", subject, "text").await;
    }
    assert_eq!(service.subjects("/v1/messages").await, ["Third", "Second"]);
    assert_eq!(
        service.count("SELECT count(*) FROM message_sources").await,
        2
    );
    assert_eq!(
        service.count("SELECT count(*) FROM message_search").await,
        2
    );
}

#[tokio::test]
async fn asks_for_the_password() {
    let credentials = Credentials {
        username: "dev".to_string(),
        password: "s:ecret".to_string(),
    };
    let service = TestService::start(500, Some(credentials)).await;
    let url = service.url("/v1/messages");

    let response = service.get("/v1/messages").await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert!(response.headers().contains_key("www-authenticate"));
    let request = service.client.get(&url).basic_auth("dev", Some("wrong"));
    assert_eq!(
        request.send().await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
    let request = service.client.get(&url).basic_auth("dev", Some("s:ecret"));
    assert_eq!(request.send().await.unwrap().status(), StatusCode::OK);
    assert_eq!(service.get("/ping").await.status(), StatusCode::OK);
}

#[tokio::test]
async fn tells_open_pages_and_stops() {
    let service = TestService::start(500, None).await;
    let mut events = service.get("/v1/events").await;
    let mut idle = service.smtp().await;
    service.send_text("siti@example.com", "First", "text").await;

    let chunk = events.chunk().await.unwrap().unwrap();
    let text = String::from_utf8(chunk.to_vec()).unwrap();
    assert_eq!(text, "event: message_created\ndata: {\"id\":\"1\"}\n\n");

    // an open page and an idle SMTP connection don't keep it from stopping
    service.shutdown.cancel();
    let stopped = tokio::time::timeout(Duration::from_secs(2), service.running).await;
    stopped.unwrap().unwrap().unwrap();
    assert!(events.chunk().await.unwrap().is_none());
    assert_eq!(idle.read().await, "421 closing the connection");
}

#[tokio::test]
async fn follows_the_smtp_rules() {
    let service = TestService::start(500, None).await;
    let mut client = service.smtp().await;
    assert!(client.command("EHLO test").await.starts_with("250 SIZE "));
    assert_eq!(client.command("AUTH PLAIN AGEAYg==").await, "235 welcome");
    assert_eq!(client.command("AUTH LOGIN").await, "334 VXNlcm5hbWU6");
    assert_eq!(client.command("YQ==").await, "334 UGFzc3dvcmQ6");
    assert_eq!(client.command("Yg==").await, "235 welcome");
    assert!(client.command("AUTH CRAM-MD5").await.starts_with("504 "));
    assert!(
        client
            .command("RCPT TO:<b@example.com>")
            .await
            .starts_with("503 ")
    );
    assert!(client.command("DATA").await.starts_with("503 "));
    assert!(
        client
            .command("MAIL FROM:<a@example.com> SIZE=99999999")
            .await
            .starts_with("552 ")
    );
    assert!(client.command("NONSENSE").await.starts_with("500 "));

    // two dots at the start of a line are one; a dot after a single LF is text
    client.start_email().await;
    let email = "Subject: One\r\n\r\n..dot\r\n\n.\nMAIL FROM:<c@example.com>\r\nend\r\n.";
    assert_eq!(client.command(email).await, "250 OK, saved as 1");
    let source = service
        .get("/v1/messages/1/source")
        .await
        .text()
        .await
        .unwrap();
    assert_eq!(
        source,
        "Subject: One\r\n\r\n.dot\r\n\n.\nMAIL FROM:<c@example.com>\r\nend\r\n"
    );
    let message = service.data("/v1/messages/1").await;
    assert_eq!(message["sender_email"], "a@example.com");

    // all commands at once (pipelining), and an email that is no email
    client
        .write("MAIL FROM:<>\r\nRCPT TO:<b@example.com>\r\nDATA\r\nnonsense\r\n.\r\nQUIT\r\n")
        .await;
    assert_eq!(client.read().await, "250 OK");
    assert_eq!(client.read().await, "250 OK");
    assert!(client.read().await.starts_with("354 "));
    assert_eq!(client.read().await, "250 OK, saved as 2");
    assert_eq!(client.read().await, "221 bye");
    assert_eq!(client.read().await, "");
    let message = service.data("/v1/messages/2").await;
    assert_eq!(message["snippet"], "nonsense");

    // a request of a browser doesn't get to the commands in its body
    let mut browser = service.smtp().await;
    browser
        .write("POST / HTTP/1.1\r\n\r\nMAIL FROM:<x@example.com>\r\n")
        .await;
    assert_eq!(browser.read().await, "");

    let mut client = service.smtp().await;
    assert!(client.command(&"x".repeat(5000)).await.starts_with("500 "));
}

#[tokio::test]
async fn refuses_a_too_large_email() {
    let service = TestService::start(500, None).await;
    let mut client = service.smtp().await;

    // one line of 24 MB fits
    client.start_email().await;
    client.write("Subject: Large\r\n\r\n").await;
    client.write(&"x".repeat(24 * 1024 * 1024)).await;
    assert_eq!(client.command("\r\n.").await, "250 OK, saved as 1");

    client.start_email().await;
    client.write(&"y".repeat(26 * 1024 * 1024)).await;
    assert!(client.command("\r\n.").await.starts_with("552 "));

    // the same connection works on
    client.start_email().await;
    assert_eq!(
        client.command("Subject: Small\r\n\r\nx\r\n.").await,
        "250 OK, saved as 2"
    );
    assert_eq!(service.subjects("/v1/messages").await, ["Small", "Large"]);
}

/// An email whose HTML and subject try to do harm.
fn harmful_email() -> Message {
    Message::builder()
        .from(mailbox_of("a@example.com"))
        .to(mailbox_of("b@example.com"))
        .subject("<script>alert(1)</script>")
        .multipart(
            MultiPart::related()
                .singlepart(SinglePart::html(
                    "<!doctype html><html><head></head><body>\
                     <img src=\"cid:logo2\"><img src=\"cid:logo\">\
                     <img src=\"https://example.com/pixel.png\">\
                     <script>alert(2)</script><a href=\"https://example.com/\">Go</a>"
                        .to_string(),
                ))
                .singlepart(
                    Attachment::new_inline("logo".to_string())
                        .body(vec![1u8], ContentType::parse("image/png").unwrap()),
                )
                .singlepart(
                    Attachment::new_inline("logo2".to_string())
                        .body(vec![2u8], ContentType::parse("image/png").unwrap()),
                ),
        )
        .unwrap()
}

#[tokio::test]
async fn shows_the_page() {
    let service = TestService::start(500, None).await;
    let page = service.get("/").await.text().await.unwrap();
    assert!(page.contains("No messages yet."));

    service
        .send_text("siti@example.com", "First", "Your code is 482913")
        .await;
    service.send(harmful_email()).await;

    let response = service.get("/").await;
    assert_eq!(response.status(), StatusCode::OK);
    let policy = response.headers()["content-security-policy"].clone();
    assert!(policy.to_str().unwrap().starts_with("default-src 'self';"));
    let page = response.text().await.unwrap();
    assert!(page.contains("<title>(2) Mailbox</title>"));
    assert!(page.contains("href=\"/messages/1\""));
    assert!(page.contains("Choose a message to read it."));
    assert!(!page.contains("<script>alert"), "{page}");

    // the filters stay in the links
    let page = service.get("/?search=code%20is&is_read=false").await;
    let page = page.text().await.unwrap();
    assert!(
        page.contains("/messages/1?search=code%20is&#38;is_read=false"),
        "{page}"
    );
    assert!(!page.contains("/messages/2"));
    let page = service.get("/?search=ab").await.text().await.unwrap();
    assert!(page.contains("search: must be 3 to 200 characters"));

    let page = service.get("/messages/1").await.text().await.unwrap();
    assert!(page.contains("aria-current=\"page\""));
    assert!(page.contains("<pre>Your code is 482913"));
    assert!(!page.contains("<iframe"));
    let page = service.get("/messages/2").await.text().await.unwrap();
    assert!(page.contains("<iframe"));
    assert!(page.contains("Load remote images"));
    assert!(!page.contains("alert(2)"));
    let page = service.get("/messages/9").await.text().await.unwrap();
    assert!(page.contains("This message was deleted."));
    for path in ["/assets/style.css", "/assets/app.js", "/assets/icon.svg"] {
        assert_eq!(service.get(path).await.status(), StatusCode::OK, "{path}");
    }
}

#[tokio::test]
async fn locks_up_the_html_of_an_email() {
    let service = TestService::start(500, None).await;
    service.send(harmful_email()).await;

    let response = service.get("/messages/1/html").await;
    let policy = response.headers()["content-security-policy"].clone();
    let policy = policy.to_str().unwrap();
    assert!(policy.contains("default-src 'none'; img-src data:;"));
    assert!(policy.contains("sandbox allow-popups"));
    assert!(!policy.contains("allow-scripts"));
    let html = response.text().await.unwrap();
    assert!(html.starts_with("<!doctype html><html><head><base target=\"_blank\">"));
    assert!(html.contains(
        "<img src=\"data:image/png;base64,Ag==\"><img src=\"data:image/png;base64,AQ==\">"
    ));

    let response = service.get("/messages/1/html?remote_images=true").await;
    let policy = response.headers()["content-security-policy"].clone();
    assert!(
        policy
            .to_str()
            .unwrap()
            .contains("img-src data: http: https:;")
    );
    assert_eq!(
        service.get("/messages/2/html").await.status(),
        StatusCode::NOT_FOUND
    );
}
