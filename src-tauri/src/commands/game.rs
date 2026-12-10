use super::state::{ensure_f95_api, ensure_sidecar, AppState};
use crate::error::AppError;
use crate::f95_api::{config::use_f95_api, game as api_game, methods as api};
use serde_json::{json, Value};
use tauri::State;

#[tauri::command]
pub async fn game_detail(state: State<'_, AppState>, thread_id: String) -> Result<Value, AppError> {
    if use_f95_api() {
        let client = ensure_f95_api(&state).await?;
        return api_game::game_detail_via_api(&client, &thread_id).await;
    }
    let client = ensure_sidecar(&state).await?;
    client.game_detail(&thread_id).await
}

#[tauri::command]
pub async fn thread_posts(
    state: State<'_, AppState>,
    thread_id: String,
    page: Option<u32>,
) -> Result<Value, AppError> {
    let client = ensure_sidecar(&state).await?;
    client.thread_posts(&thread_id, page.unwrap_or(1)).await
}

#[tauri::command]
pub async fn thread_reviews(
    state: State<'_, AppState>,
    thread_id: String,
    page: Option<u32>,
    sort: Option<String>,
    stars: Option<u32>,
    mention: Option<String>,
    version: Option<String>,
    recent: Option<bool>,
) -> Result<Value, AppError> {
    let client = ensure_sidecar(&state).await?;
    let mut params = serde_json::Map::new();
    params.insert("threadId".into(), Value::String(thread_id));
    if let Some(p) = page {
        params.insert("page".into(), Value::from(p));
    }
    if let Some(s) = sort {
        params.insert("sort".into(), Value::String(s));
    }
    if let Some(st) = stars {
        params.insert("stars".into(), Value::from(st));
    }
    if let Some(m) = mention {
        params.insert("mention".into(), Value::String(m));
    }
    if let Some(v) = version {
        params.insert("version".into(), Value::String(v));
    }
    if let Some(r) = recent {
        params.insert("recent".into(), Value::Bool(r));
    }
    client.thread_reviews(Value::Object(params)).await
}

#[tauri::command]
pub async fn thread_reply(
    state: State<'_, AppState>,
    thread_id: String,
    message: String,
) -> Result<Value, AppError> {
    let client = ensure_sidecar(&state).await?;
    client.thread_reply(&thread_id, &message).await
}

#[tauri::command]
pub async fn bbcode_preview(
    state: State<'_, AppState>,
    thread_id: String,
    bb_code: String,
) -> Result<Value, AppError> {
    let client = ensure_sidecar(&state).await?;
    client.bbcode_preview(&thread_id, &bb_code).await
}

#[tauri::command]
pub async fn resolve_post(
    state: State<'_, AppState>,
    post_id: Option<String>,
    url: Option<String>,
) -> Result<Value, AppError> {
    let client = ensure_sidecar(&state).await?;
    if let Some(u) = url.filter(|s| !s.trim().is_empty()) {
        return client.resolve_f95_url(&u).await;
    }
    let id = post_id.unwrap_or_default();
    if id.trim().is_empty() {
        return Err(AppError::Other("postId or url required".into()));
    }
    client.resolve_post(&id).await
}

#[tauri::command]
pub async fn get_following(state: State<'_, AppState>) -> Result<Value, AppError> {
    let client = ensure_sidecar(&state).await?;
    client.get_following().await
}

#[tauri::command]
pub async fn get_watched_threads(
    state: State<'_, AppState>,
    page: Option<u32>,
) -> Result<Value, AppError> {
    if use_f95_api() {
        let client = ensure_f95_api(&state).await?;
        return api::get_watched_threads(&client, page).await;
    }
    let client = ensure_sidecar(&state).await?;
    let mut params = serde_json::Map::new();
    if let Some(p) = page {
        params.insert("page".into(), Value::from(p));
    }
    client.get_watched_threads(params).await
}

/// Thread watch-state probe.
///
/// f95-api MVP has no `GET /v1/watch/{id}/state` (or equivalent). Even when
/// `USE_F95_API` is on, this command stays on the Node sidecar until the API
/// grows that endpoint — do not derive from paginated watched-list membership.
#[tauri::command]
pub async fn get_thread_watch_state(
    state: State<'_, AppState>,
    thread_id: String,
) -> Result<Value, AppError> {
    let client = ensure_sidecar(&state).await?;
    client
        .get_thread_watch_state(json!({ "threadId": thread_id }))
        .await
}

#[tauri::command]
pub async fn watch_thread(
    state: State<'_, AppState>,
    thread_id: String,
) -> Result<Value, AppError> {
    if use_f95_api() {
        let client = ensure_f95_api(&state).await?;
        return api::watch_thread(&client, &thread_id).await;
    }
    let client = ensure_sidecar(&state).await?;
    client.watch_thread(&thread_id).await
}

#[tauri::command]
pub async fn unwatch_thread(
    state: State<'_, AppState>,
    thread_id: String,
) -> Result<Value, AppError> {
    if use_f95_api() {
        let client = ensure_f95_api(&state).await?;
        return api::unwatch_thread(&client, &thread_id).await;
    }
    let client = ensure_sidecar(&state).await?;
    client.unwatch_thread(&thread_id).await
}
