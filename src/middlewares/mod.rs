//! What happens around every request.

mod auth_middleware;
mod request_middleware;

pub use auth_middleware::authenticate;
pub use request_middleware::handle_request;
