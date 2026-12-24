//! Small tools shared by all layers.

mod email;
mod json;
mod link;
mod logger;
mod response;

pub use email::{has_remote_images, read_attachment, read_detail, read_email, read_html};
pub use json::{serialize_id, serialize_optional_id, serialize_timestamp};
pub use link::percent_encode;
pub use logger::init_logger;
pub use response::{REQUEST_ID, request_id, write};
