//! Reads emails. The format (MIME) is old and complicated, so the library
//! mail-parser does the hard part.

use chrono::{SubsecRound, Utc};
use mail_parser::{AddressList, HeaderForm, Message as ParsedEmail, MessageParser, PartKind};

use crate::models::{
    Attachment, AttachmentContent, Header, Message, MessageDetail, NewMessage, ReceivedEmail,
    Recipient, RecipientKind,
};

const SNIPPET_LENGTH: usize = 200;
// enough to find an email by; a text of many megabytes would fill the index
const MAX_SEARCH_LENGTH: usize = 100_000;

/// Reads what the list and the search need. An email that isn't valid is saved
/// too, with what can be read: a test tool must show the broken ones above all.
pub fn read_email(email: ReceivedEmail) -> NewMessage {
    let mut message = NewMessage {
        header_message_id: String::new(),
        sender_name: String::new(),
        sender_email: String::new(),
        recipients: Vec::new(),
        subject: String::new(),
        snippet: String::new(),
        byte_size: email.content.len() as i64,
        attachment_count: 0,
        // microseconds, as in the API
        created_at: Utc::now().trunc_subsecs(6),
        search: String::new(),
        content: Vec::new(),
    };
    let mut attachment_names: Vec<String> = Vec::new();

    let text = match MessageParser::new().parse(&email.content) {
        Some(parsed) => {
            message.header_message_id = parsed.message_id().unwrap_or_default().to_string();
            message.subject = single_spaces(parsed.subject().unwrap_or_default());
            if let Some(senders) = parsed.from()
                && let Some(sender) = senders.first()
            {
                message.sender_name = sender.name().unwrap_or_default().to_string();
                message.sender_email = sender.address().unwrap_or_default().to_string();
            }
            add_recipients(&mut message.recipients, RecipientKind::To, parsed.to());
            add_recipients(&mut message.recipients, RecipientKind::Cc, parsed.cc());
            for attachment in list_attachments(&parsed) {
                attachment_names.push(attachment.filename);
            }
            read_text(&parsed)
        }
        None => String::from_utf8_lossy(&email.content).to_string(),
    };

    if message.sender_email.is_empty() {
        message.sender_email = email.sender;
    }
    // whoever isn't in the headers was in Bcc
    for address in email.recipients {
        let mut known = false;
        for recipient in &message.recipients {
            if recipient.email.eq_ignore_ascii_case(&address) {
                known = true;
            }
        }
        if !known {
            message.recipients.push(Recipient {
                message_id: 0,
                kind: RecipientKind::Bcc,
                name: String::new(),
                email: address,
            });
        }
    }

    message.attachment_count = attachment_names.len() as i64;
    let text = single_spaces(&text);
    // a character can take several bytes, so chars() and not bytes are counted
    message.snippet = text.chars().take(SNIPPET_LENGTH).collect();

    let mut search: Vec<String> = Vec::new();
    search.push(message.subject.clone());
    search.push(message.sender_name.clone());
    search.push(message.sender_email.clone());
    for recipient in &message.recipients {
        search.push(recipient.name.clone());
        search.push(recipient.email.clone());
    }
    search.extend(attachment_names);
    search.push(text);
    // a line per field, so that a search never matches across two of them
    message.search = search.join("\n").chars().take(MAX_SEARCH_LENGTH).collect();

    message.content = email.content;
    message
}

/// Reads the contents of an email for the page of one email.
pub fn read_detail(message: Message, content: &[u8]) -> MessageDetail {
    let mut detail = MessageDetail {
        message,
        text: String::new(),
        html: String::new(),
        headers: Vec::new(),
        attachments: Vec::new(),
    };
    let Some(parsed) = MessageParser::new().parse(content) else {
        detail.text = String::from_utf8_lossy(content).to_string();
        return detail;
    };

    detail.text = read_text(&parsed);
    for part in parsed.html_body() {
        // the library also lists plain text here, turned into HTML
        if matches!(part.kind(), PartKind::Html)
            && let Some(html) = part.text()
        {
            detail.html.push_str(&html);
        }
    }
    for header in parsed.headers() {
        let value = header.parse_as(HeaderForm::Text);
        detail.headers.push(Header {
            name: header.raw_name().to_string(),
            value: single_spaces(value.value().as_text().unwrap_or_default()),
        });
    }
    detail.attachments = list_attachments(&parsed);
    detail
}

/// Reads one attachment, counted from 1. `None` when there is no such one.
pub fn read_attachment(content: &[u8], number: usize) -> Option<AttachmentContent> {
    // `?` works on an Option as well: it returns None at once
    let parsed = MessageParser::new().parse(content)?;
    let index = number.checked_sub(1)?;
    let part = parsed.attachments().nth(index)?;
    let attachment = list_attachments(&parsed).into_iter().nth(index)?;
    Some(AttachmentContent {
        attachment,
        content: part.decoded().to_vec(),
    })
}

fn list_attachments(parsed: &ParsedEmail) -> Vec<Attachment> {
    let mut attachments = Vec::new();
    for part in parsed.attachments() {
        let number = attachments.len() + 1;
        let content_type = match part.content_type() {
            Some(value) => match value.subtype() {
                Some(subtype) => format!("{}/{}", value.ctype(), subtype),
                None => value.ctype().to_string(),
            },
            None => "application/octet-stream".to_string(),
        };
        let filename = match part.attachment_name() {
            Some(name) if !name.trim().is_empty() => single_spaces(name),
            _ => format!("attachment-{number}"),
        };
        attachments.push(Attachment {
            number,
            filename,
            content_type,
            byte_size: part.decoded_len(),
            content_id: part.content_id().unwrap_or_default().to_string(),
        });
    }
    attachments
}

/// The text of the email, or its HTML as text when it has no other.
fn read_text(parsed: &ParsedEmail) -> String {
    let mut texts: Vec<String> = Vec::new();
    for text in parsed.text_bodies() {
        texts.push(text.to_string());
    }
    texts.join("\n")
}

fn add_recipients(
    recipients: &mut Vec<Recipient>,
    kind: RecipientKind,
    addresses: Option<AddressList>,
) {
    let Some(addresses) = addresses else {
        return;
    };
    for mailbox in addresses.mailboxes() {
        recipients.push(Recipient {
            message_id: 0,
            kind,
            name: mailbox.name().unwrap_or_default().to_string(),
            email: mailbox.address().unwrap_or_default().to_string(),
        });
    }
}

/// Turns every run of spaces and line breaks into one space.
fn single_spaces(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ")
}
