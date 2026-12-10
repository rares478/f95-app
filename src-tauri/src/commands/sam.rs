use super::state::{ensure_f95_api, ensure_sidecar, AppState};
use crate::error::AppError;
use crate::f95_api::{config::use_f95_api, methods as api};
use serde_json::Value;
use tauri::State;

#[tauri::command]
pub async fn sam_list(state: State<'_, AppState>, filters: Value) -> Result<Value, AppError> {
    if use_f95_api() {
        let client = ensure_f95_api(&state).await?;
        return api::sam_list(&client, &filters).await;
    }
    let client = ensure_sidecar(&state).await?;
    client.sam_list(filters).await
}

#[tauri::command]
pub async fn sam_options(state: State<'_, AppState>, category: String) -> Result<Value, AppError> {
    if use_f95_api() {
        let client = ensure_f95_api(&state).await?;
        return api::sam_options(&client, &category).await;
    }
    let client = ensure_sidecar(&state).await?;
    client.sam_options(&category).await
}
