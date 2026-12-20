use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use reqwest::header::InvalidHeaderValue;
use thiserror::Error;

use crate::library::kepubify::KepubifyError;
use crate::library::polish::PolishCoverError;

#[derive(Error, Debug)]
pub enum AppError {
    #[error("an author with that name already exists")]
    DuplicateAuthor,

    #[error("a shelf with that name already exists")]
    DuplicateShelf,

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("UUID parse error: {0}")]
    Uuid(#[from] uuid::Error),

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("HTTP client error: {0}")]
    Reqwest(#[from] reqwest::Error),

    #[error("Invalid path: {0}")]
    InvalidPath(String),

    #[error("Scan error: {0}")]
    Scan(String),

    #[error("Epub error: {0}")]
    DocError(#[from] epub::doc::DocError),

    #[error("Internal error: {0}")]
    Internal(String),

    #[error("Not Found error: {0}")]
    NotFound(String),

    #[error("Bad request: {0}")]
    BadRequest(String),

    #[error("Method not allowed")]
    MethodNotAllowed,

    #[error("Image error: {0}")]
    Image(#[from] image::ImageError),

    #[error("URL parse error: {0}")]
    Url(#[from] url::ParseError),

    #[error("Config error: {0}")]
    Config(#[from] config::ConfigError),

    #[error("base64 decode parse error: {0}")]
    Base64Decode(#[from] base64::DecodeError),

    #[error("Invalid header value: {0}")]
    InvalidHeaderValue(#[from] InvalidHeaderValue),

    #[error("HTTP error: {0}")]
    Http(#[from] axum::http::Error),

    #[error("MongoDB error: {0}")]
    MongoDB(#[from] mongodb::error::Error),

    #[error("BSON serialization error: {0}")]
    BsonSer(#[from] mongodb::bson::ser::Error),

    #[error("MongoDB did not return an ObjectId for the inserted document")]
    InvalidObjectId,

    #[error("ZIP file error: {0}")]
    Zip(#[from] zip::result::ZipError),

    #[error("SCSS compile error in `{path}`: {source}")]
    Scss {
        path: String,
        #[source]
        source: Box<grass::Error>,
    },

    #[error("Failed to write CSS to `{path}`: {source}")]
    CssWrite {
        path: String,
        #[source]
        source: std::io::Error,
    },

    #[error("Template render error: {0}")]
    Askama(#[from] askama::Error),

    #[error(transparent)]
    Kepubify(#[from] KepubifyError),

    #[error(transparent)]
    EbookPolishCover(#[from] PolishCoverError),

    #[error("invalid id: {0} does not fit in an i64")]
    InvalidId(u64),
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let status = match self {
            AppError::BsonSer(_)
            | AppError::Zip(_)
            | AppError::Config(_)
            | AppError::MongoDB(_)
            | AppError::InvalidObjectId
            | AppError::Scss { .. }
            | AppError::CssWrite { .. }
            | AppError::Askama(_)
            | AppError::Reqwest(_) => StatusCode::INTERNAL_SERVER_ERROR,
            AppError::DuplicateAuthor => StatusCode::CONFLICT,
            AppError::Json(_) => StatusCode::BAD_REQUEST,
            AppError::InvalidId(_) => StatusCode::BAD_REQUEST,
            AppError::Uuid(_) => StatusCode::BAD_REQUEST,
            AppError::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
            AppError::InvalidPath(_) => StatusCode::BAD_REQUEST,
            AppError::Scan(_) => StatusCode::INTERNAL_SERVER_ERROR,
            AppError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
            AppError::DocError(_) => StatusCode::INTERNAL_SERVER_ERROR,
            AppError::Image(_) => StatusCode::INTERNAL_SERVER_ERROR,
            AppError::BadRequest(_) => StatusCode::BAD_REQUEST,
            AppError::MethodNotAllowed => StatusCode::METHOD_NOT_ALLOWED,
            AppError::NotFound(_) => StatusCode::NOT_FOUND,
            AppError::Url(_) => StatusCode::BAD_REQUEST,
            AppError::Base64Decode(_) => StatusCode::BAD_REQUEST,
            AppError::Http(_) => StatusCode::BAD_REQUEST,
            AppError::InvalidHeaderValue(_) => StatusCode::INTERNAL_SERVER_ERROR,
            AppError::DuplicateAuthor | AppError::DuplicateShelf => StatusCode::CONFLICT,
            AppError::Kepubify(ref err) => match err {
                KepubifyError::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
                KepubifyError::NotFound => StatusCode::NOT_FOUND,
                KepubifyError::NotEpub => StatusCode::BAD_REQUEST,
                KepubifyError::TargetExists(_) => StatusCode::CONFLICT,
                KepubifyError::Conversion(_)
                | KepubifyError::Io(_)
                | KepubifyError::Task(_)
                | KepubifyError::Database(_) => StatusCode::INTERNAL_SERVER_ERROR,
            },
            AppError::EbookPolishCover(ref err) => match err {
                PolishCoverError::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
                PolishCoverError::NotFound => StatusCode::NOT_FOUND,
                PolishCoverError::NoCover => StatusCode::NOT_FOUND,
                PolishCoverError::UnsupportedFormat => StatusCode::BAD_REQUEST,
                PolishCoverError::Polish(_)
                | PolishCoverError::Io(_)
                | PolishCoverError::Task(_)
                | PolishCoverError::Database(_)
                | PolishCoverError::Image(_) => StatusCode::INTERNAL_SERVER_ERROR,
            },
        };

        (status, self.to_string()).into_response()
    }
}
