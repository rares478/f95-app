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
        "AUTH_REQUIRED" => map_auth_required(message),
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

/// Map `AUTH_REQUIRED` without treating session / login-page redirects as bad credentials.
///
/// Order: 2FA hint → allowlisted credential failures → everything else as session Protocol.
fn map_auth_required(message: String) -> AppError {
    let lower = message.to_ascii_lowercase();
    if lower.contains("two-factor") {
        AppError::TwoFactorRequired
    } else if is_credential_failure(&lower) {
        AppError::InvalidCredentials(message)
    } else {
        AppError::Protocol(format!("auth required: {message}"))
    }
}

/// Exact allowlist of f95-api login credential-failure messages (case-insensitive).
/// Do **not** use naive `contains("login")` — session strings mention login pages / re-login.
fn is_credential_failure(lower: &str) -> bool {
    const ALLOWLIST: &[&str] = &["invalid credentials"];
    ALLOWLIST.iter().any(|allowed| lower == *allowed)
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
    fn maps_auth_required_invalid_credentials() {
        let err = map_api_error(
            401,
            r#"{"code":"AUTH_REQUIRED","message":"invalid credentials","retryable":false}"#,
        );
        match err {
            AppError::InvalidCredentials(msg) => assert_eq!(msg, "invalid credentials"),
            other => panic!("expected InvalidCredentials, got {other:?}"),
        }
    }

    #[test]
    fn maps_auth_required_two_factor() {
        let err = map_api_error(
            401,
            r#"{"code":"AUTH_REQUIRED","message":"two-factor authentication required","retryable":false}"#,
        );
        match err {
            AppError::TwoFactorRequired => {}
            other => panic!("expected TwoFactorRequired, got {other:?}"),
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
    fn maps_auth_required_dl_login_page_session_to_protocol() {
        // Real f95-api unmask string — must NOT become InvalidCredentials via contains("login").
        let message = "dl URL hit the login page; session expired — please re-login";
        let body = format!(
            r#"{{"code":"AUTH_REQUIRED","message":"{message}","retryable":false}}"#
        );
        let err = map_api_error(401, &body);
        match err {
            AppError::Protocol(msg) => {
                assert!(msg.contains(message), "msg={msg}");
            }
            other => panic!(
                "expected Protocol for session login-page AUTH_REQUIRED, got {other:?}"
            ),
        }
    }

    #[test]
    fn maps_auth_required_dl_post_and_masked_login_page_to_protocol() {
        for message in [
            "dl POST hit the login page; session expired — please re-login",
            "masked URL hit the login page; session expired — please re-login",
            "login appeared to succeed but account page does not show a user",
        ] {
            let body = format!(
                r#"{{"code":"AUTH_REQUIRED","message":"{message}","retryable":false}}"#
            );
            let err = map_api_error(401, &body);
            match err {
                AppError::Protocol(msg) => {
                    assert!(msg.contains(message), "msg={msg}");
                }
                other => panic!(
                    "expected Protocol for {message:?}, got {other:?}"
                ),
            }
        }
    }

    #[test]
    fn maps_auth_required_bare_login_word_to_protocol() {
        // Brief sample "login" is not an allowlisted credential failure.
        let err = map_api_error(
            401,
            r#"{"code":"AUTH_REQUIRED","message":"login","retryable":false}"#,
        );
        match err {
            AppError::Protocol(msg) => assert!(msg.contains("login"), "msg={msg}"),
            other => panic!("expected Protocol, got {other:?}"),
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
