//! One error shape for the whole API: `{ "error": "<English text>", "code": "<snake_case>" }`.
//! `code` is the stable part: the UI maps it to a German sentence. Code outside the route
//! handlers (plugins, the vault, logins) returns the same type, so a failure at a plugin or
//! over the network is a 502 and a 504, not a 400 with the caller blamed.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub error: String,
}

/// The code of an error that has no specific one: the status, in words.
pub fn status_code_name(status: StatusCode) -> &'static str {
    match status {
        StatusCode::BAD_REQUEST => "bad_request",
        StatusCode::UNAUTHORIZED => "unauthorized",
        StatusCode::FORBIDDEN => "forbidden",
        StatusCode::NOT_FOUND => "not_found",
        StatusCode::METHOD_NOT_ALLOWED => "method_not_allowed",
        StatusCode::CONFLICT => "conflict",
        StatusCode::TOO_MANY_REQUESTS => "rate_limited",
        StatusCode::PAYLOAD_TOO_LARGE => "too_large",
        StatusCode::UNSUPPORTED_MEDIA_TYPE => "unsupported_media_type",
        StatusCode::UNPROCESSABLE_ENTITY => "unprocessable",
        StatusCode::BAD_GATEWAY => "upstream_failed",
        StatusCode::SERVICE_UNAVAILABLE => "unavailable",
        StatusCode::GATEWAY_TIMEOUT => "timeout",
        _ if status.is_server_error() => "internal",
        _ => "bad_request",
    }
}

impl ApiError {
    /// An error with the generic code of its status.
    pub fn new(status: StatusCode, error: impl Into<String>) -> Self {
        Self::coded(status, status_code_name(status), error)
    }

    pub fn coded(status: StatusCode, code: &'static str, error: impl Into<String>) -> Self {
        Self {
            status,
            code,
            error: error.into(),
        }
    }

    /// 400: the caller sent something that cannot work.
    pub fn bad(code: &'static str, error: impl Into<String>) -> Self {
        Self::coded(StatusCode::BAD_REQUEST, code, error)
    }

    pub fn not_found(code: &'static str, error: impl Into<String>) -> Self {
        Self::coded(StatusCode::NOT_FOUND, code, error)
    }

    pub fn conflict(code: &'static str, error: impl Into<String>) -> Self {
        Self::coded(StatusCode::CONFLICT, code, error)
    }

    /// 502: a plugin, Composio or another service we called failed.
    pub fn upstream(code: &'static str, error: impl Into<String>) -> Self {
        Self::coded(StatusCode::BAD_GATEWAY, code, error)
    }

    /// 504: the service we called did not answer in time.
    pub fn timeout(code: &'static str, error: impl Into<String>) -> Self {
        Self::coded(StatusCode::GATEWAY_TIMEOUT, code, error)
    }
}

/// Plain texts from code that has no type of its own yet are the caller's problem (400).
impl From<String> for ApiError {
    fn from(error: String) -> Self {
        Self::new(StatusCode::BAD_REQUEST, error)
    }
}

impl From<&str> for ApiError {
    fn from(error: &str) -> Self {
        Self::new(StatusCode::BAD_REQUEST, error)
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.error)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(json!({ "error": self.error, "code": self.code })),
        )
            .into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_status_has_a_stable_code() {
        let names = [
            (StatusCode::BAD_REQUEST, "bad_request"),
            (StatusCode::UNAUTHORIZED, "unauthorized"),
            (StatusCode::FORBIDDEN, "forbidden"),
            (StatusCode::NOT_FOUND, "not_found"),
            (StatusCode::METHOD_NOT_ALLOWED, "method_not_allowed"),
            (StatusCode::CONFLICT, "conflict"),
            (StatusCode::TOO_MANY_REQUESTS, "rate_limited"),
            (StatusCode::PAYLOAD_TOO_LARGE, "too_large"),
            (StatusCode::UNSUPPORTED_MEDIA_TYPE, "unsupported_media_type"),
            (StatusCode::UNPROCESSABLE_ENTITY, "unprocessable"),
            (StatusCode::BAD_GATEWAY, "upstream_failed"),
            (StatusCode::SERVICE_UNAVAILABLE, "unavailable"),
            (StatusCode::GATEWAY_TIMEOUT, "timeout"),
            (StatusCode::INTERNAL_SERVER_ERROR, "internal"),
            (StatusCode::NOT_IMPLEMENTED, "internal"),
            (StatusCode::IM_A_TEAPOT, "bad_request"),
        ];
        for (status, name) in names {
            assert_eq!(status_code_name(status), name, "{status}");
            assert_eq!(ApiError::new(status, "x").code, name);
        }
    }

    #[test]
    fn the_response_is_exactly_error_and_code() {
        let response = ApiError::upstream("upstream_failed", "The plugin is down").into_response();
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
        let bytes = futures_body(response);
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            value,
            json!({"error": "The plugin is down", "code": "upstream_failed"})
        );
    }

    #[test]
    fn plain_texts_blame_the_caller() {
        let error: ApiError = "nope".into();
        assert_eq!(
            (error.status, error.code),
            (StatusCode::BAD_REQUEST, "bad_request")
        );
    }

    fn futures_body(response: Response) -> Vec<u8> {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(axum::body::to_bytes(response.into_body(), usize::MAX))
            .unwrap()
            .to_vec()
    }
}
