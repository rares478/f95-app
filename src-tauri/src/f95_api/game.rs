//! Game detail via f95-api: newui first, then legacy (app-side fallback).

use std::future::Future;

use serde::Deserialize;
use serde_json::Value;

use super::client::F95ApiClient;
use crate::error::AppError;

/// Response shape from `GET /v1/games/{id}/newui`.
#[derive(Debug, Clone, Deserialize)]
pub struct NewUiEnvelope {
    pub available: bool,
    pub data: Option<Value>,
}

/// Core fallback: use newui `data` when available + object; else call legacy.
pub async fn resolve_game_detail_fallback<FN, FL, FutN, FutL>(
    fetch_newui: FN,
    fetch_legacy: FL,
) -> Result<Value, AppError>
where
    FN: FnOnce() -> FutN,
    FutN: Future<Output = Result<NewUiEnvelope, AppError>>,
    FL: FnOnce() -> FutL,
    FutL: Future<Output = Result<Value, AppError>>,
{
    let newui = fetch_newui().await?;
    if newui.available {
        if let Some(data) = newui.data {
            if data.is_object() {
                return Ok(data);
            }
        }
    }
    fetch_legacy().await
}

/// `GET /v1/games/{id}/newui` then optionally `GET /v1/games/{id}/legacy`.
pub async fn game_detail_via_api(
    client: &F95ApiClient,
    thread_id: &str,
) -> Result<Value, AppError> {
    let id = thread_id.trim();
    if id.is_empty() {
        return Err(AppError::Other("threadId required".into()));
    }
    let newui_path = format!("/v1/games/{id}/newui");
    let legacy_path = format!("/v1/games/{id}/legacy");
    resolve_game_detail_fallback(
        || client.get_json::<NewUiEnvelope>(&newui_path),
        || client.get_json::<Value>(&legacy_path),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[tokio::test]
    async fn uses_newui_data_when_available() {
        let legacy_called = AtomicBool::new(false);
        let result = resolve_game_detail_fallback(
            || async {
                Ok(NewUiEnvelope {
                    available: true,
                    data: Some(json!({
                        "layout": "gamePage",
                        "threadId": "123",
                        "title": "Desert Stalker"
                    })),
                })
            },
            || async {
                legacy_called.store(true, Ordering::SeqCst);
                Ok(json!({ "layout": "classic", "threadId": "123" }))
            },
        )
        .await
        .expect("newui available should succeed");

        assert_eq!(result["layout"], "gamePage");
        assert_eq!(result["threadId"], "123");
        assert!(
            !legacy_called.load(Ordering::SeqCst),
            "legacy must not be called when newui data is available"
        );
    }

    #[tokio::test]
    async fn falls_back_to_legacy_when_unavailable() {
        let legacy_called = AtomicBool::new(false);
        let result = resolve_game_detail_fallback(
            || async {
                Ok(NewUiEnvelope {
                    available: false,
                    data: None,
                })
            },
            || async {
                legacy_called.store(true, Ordering::SeqCst);
                Ok(json!({
                    "layout": "classic",
                    "threadId": "456",
                    "title": "Classic Game"
                }))
            },
        )
        .await
        .expect("legacy fallback should succeed");

        assert_eq!(result["layout"], "classic");
        assert_eq!(result["threadId"], "456");
        assert!(
            legacy_called.load(Ordering::SeqCst),
            "legacy must be called when newui is unavailable"
        );
    }

    #[tokio::test]
    async fn falls_back_when_available_but_data_not_object() {
        let legacy_called = AtomicBool::new(false);
        let result = resolve_game_detail_fallback(
            || async {
                Ok(NewUiEnvelope {
                    available: true,
                    data: Some(json!("not-an-object")),
                })
            },
            || async {
                legacy_called.store(true, Ordering::SeqCst);
                Ok(json!({ "layout": "classic", "threadId": "789" }))
            },
        )
        .await
        .expect("legacy fallback should succeed");

        assert_eq!(result["layout"], "classic");
        assert!(legacy_called.load(Ordering::SeqCst));
    }
}
