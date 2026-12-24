use axum::http::StatusCode;

/// Every error of the service. `Known` has a message meant for the client.
/// `Unexpected` is anything else, such as a database error: it is logged, and
/// answered as 500 without its message.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("{message}")]
    Known { status: StatusCode, message: String },
    // #[from] lets `?` turn an anyhow::Error into this one by itself
    #[error(transparent)]
    Unexpected(#[from] anyhow::Error),
}

/// Short for a result whose error is an `AppError`.
pub type AppResult<T> = Result<T, AppError>;

impl AppError {
    /// The 400 for a field that breaks a rule.
    pub fn invalid(field: &str, rule: &str) -> AppError {
        AppError::Known {
            status: StatusCode::BAD_REQUEST,
            message: format!("{field}: {rule}"),
        }
    }

    pub fn invalid_body() -> AppError {
        AppError::Known {
            status: StatusCode::BAD_REQUEST,
            message: "the request body is not valid JSON".to_string(),
        }
    }

    pub fn unauthorized() -> AppError {
        AppError::Known {
            status: StatusCode::UNAUTHORIZED,
            message: "sign in first".to_string(),
        }
    }

    pub fn message_not_found() -> AppError {
        AppError::Known {
            status: StatusCode::NOT_FOUND,
            message: "message not found".to_string(),
        }
    }

    pub fn attachment_not_found() -> AppError {
        AppError::Known {
            status: StatusCode::NOT_FOUND,
            message: "attachment not found".to_string(),
        }
    }

    pub fn route_not_found() -> AppError {
        AppError::Known {
            status: StatusCode::NOT_FOUND,
            message: "Not Found".to_string(),
        }
    }

    pub fn method_not_allowed() -> AppError {
        AppError::Known {
            status: StatusCode::METHOD_NOT_ALLOWED,
            message: "Method Not Allowed".to_string(),
        }
    }
}
