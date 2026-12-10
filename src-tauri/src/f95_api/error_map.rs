//! Map f95-api JSON error bodies onto `AppError`.

use serde::Deserialize;

use crate::error::AppError;

#[derive(Debug, Deserialize)]
struct ApiErrorBody {
    code: String,
    #[serde(default)]
    message: String,
}

/// Map an HTTP status + response body from f95-api into `AppError`.
pub fn map_api_error(status: u16, body: &str) -> AppError {
    match serde_json::from_str::<ApiErrorBody>(body) {
        Ok(parsed) => map_parsed(parsed),
        Err(_) => {
            let snippet = truncate(body.trim(), 200);
            if snippet.is_empty() {
                AppError::Protocol(format!("f95-api HTTP {status}: empty error body"))
            } else {
                AppError::Protocol(format!("f95-api HTTP {status}: {snippet}"))
            }
        }
    }
}

fn map_parsed(parsed: ApiErrorBody) -> AppError {
    let message = if parsed.message.is_empty() {
        parsed.code.clone()
    } else {
        parsed.message.clone()
    };

    match parsed.code.as_str() {
        "AUTH_REQUIRED" => {
            if is_loginish(&message) {
                AppError::InvalidCredentials(message)
            } else {
                AppError::Protocol(format!("auth required: {message}"))
            }
        }
        "UNAUTHORIZED" => AppError::Protocol(format!("unauthorized: {message}")),
        "RESOLVER_BLOCKED" => AppError::Cloudflare(message),
        "UPSTREAM_UNAVAILABLE" | "UPSTREAM_RATE_LIMITED" => {
            // No dedicated network/upstream variant on AppError; Protocol carries the API message.
            AppError::Protocol(format!("{}: {message}", parsed.code.to_ascii_lowercase()))
        }
        "UPSTREAM_LAYOUT_CHANGED" => {
            AppError::Protocol(format!("upstream layout changed: {message}"))
        }
        _ => AppError::Protocol(format!("{}: {message}", parsed.code)),
    }
}

fn is_loginish(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("login")
        || lower.contains("credential")
        || lower.contains("password")
        || lower.contains("invalid user")
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let truncated: String = s.chars().take(max).collect();
        format!("{truncated}…")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_auth_required() {
        let err = map_api_error(
            401,
            r#"{"code":"AUTH_REQUIRED","message":"login","retryable":false}"#,
        );
        match err {
            AppError::InvalidCredentials(msg) => assert_eq!(msg, "login"),
            other => panic!("expected InvalidCredentials, got {other:?}"),
        }
    }

    #[test]
    fn maps_auth_required_session_to_protocol() {
        let err = map_api_error(
            401,
            r#"{"code":"AUTH_REQUIRED","message":"not logged in","retryable":false}"#,
        );
        match err {
            AppError::Protocol(msg) => {
                assert!(msg.contains("not logged in"), "msg={msg}");
            }
            other => panic!("expected Protocol for session AUTH_REQUIRED, got {other:?}"),
        }
    }

    #[test]
    fn maps_unauthorized() {
        let err = map_api_error(
            401,
            r#"{"code":"UNAUTHORIZED","message":"Invalid or missing API token","retryable":false}"#,
        );
        match err {
            AppError::Protocol(msg) => {
                assert!(msg.contains("Invalid or missing API token"), "msg={msg}");
            }
            other => panic!("expected Protocol, got {other:?}"),
        }
    }

    #[test]
    fn maps_resolver_blocked() {
        let err = map_api_error(
            403,
            r#"{"code":"RESOLVER_BLOCKED","message":"captcha","retryable":true}"#,
        );
        match err {
            AppError::Cloudflare(msg) => assert_eq!(msg, "captcha"),
            other => panic!("expected Cloudflare, got {other:?}"),
        }
    }

    #[test]
    fn maps_upstream_unavailable() {
        let err = map_api_error(
            502,
            r#"{"code":"UPSTREAM_UNAVAILABLE","message":"down","retryable":true}"#,
        );
        match err {
            AppError::Protocol(msg) => assert!(msg.contains("down"), "msg={msg}"),
            other => panic!("expected Protocol, got {other:?}"),
        }
    }

    #[test]
    fn maps_upstream_rate_limited() {
        let err = map_api_error(
            429,
            r#"{"code":"UPSTREAM_RATE_LIMITED","message":"slow down","retryable":true}"#,
        );
        match err {
            AppError::Protocol(msg) => assert!(msg.contains("slow down"), "msg={msg}"),
            other => panic!("expected Protocol, got {other:?}"),
        }
    }

    #[test]
    fn maps_upstream_layout_changed() {
        let err = map_api_error(
            500,
            r#"{"code":"UPSTREAM_LAYOUT_CHANGED","message":"selector missing","retryable":false}"#,
        );
        match err {
            AppError::Protocol(msg) => assert!(msg.contains("selector missing"), "msg={msg}"),
            other => panic!("expected Protocol, got {other:?}"),
        }
    }

    #[test]
    fn maps_unknown_code_to_protocol() {
        let err = map_api_error(
            400,
            r#"{"code":"BAD_REQUEST","message":"bad","retryable":false}"#,
        );
        match err {
            AppError::Protocol(msg) => assert!(msg.contains("bad"), "msg={msg}"),
            other => panic!("expected Protocol, got {other:?}"),
        }
    }

    #[test]
    fn maps_non_json_body_to_protocol() {
        let err = map_api_error(500, "not json");
        match err {
            AppError::Protocol(msg) => {
                assert!(msg.contains("500") || msg.contains("not json"), "msg={msg}");
            }
            other => panic!("expected Protocol, got {other:?}"),
        }
    }
}
