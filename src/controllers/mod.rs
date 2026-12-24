//! Handles the requests: the web page, and one module per version of the API.

mod page_controller;
pub mod v1;

pub use page_controller::PageController;
