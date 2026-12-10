use super::state::{ensure_f95_api, ensure_sidecar, AppState, ProfileDto};
use crate::error::AppError;
use crate::f95_api::{config::use_f95_api, methods as api};
use crate::sidecar;
use serde_json::Value;
use tauri::State;

fn auth_fail_label(err: &AppError) -> &'static str {
    match err {
        AppError::InvalidCredentials(_) => "invalid_credentials",
        AppError::TwoFactorRequired => "two_factor",
        AppError::Cloudflare(_) => "cloudflare",
        AppError::NotInitialized
        | AppError::SidecarTimeout(_)
        | AppError::SidecarCrash
        | AppError::Protocol(_) => "sidecar",
        _ => "other",
    }
}

#[tauri::command]
pub async fn login(
    state: State<'_, AppState>,
    username: String,
    password: String,
) -> Result<(), AppError> {
    if use_f95_api() {
        let client = match ensure_f95_api(&state).await {
            Ok(client) => client,
            Err(e) => {
                crate::app_log::warn("auth", format!("login failed: {}", auth_fail_label(&e)));
                return Err(e);
            }
        };
        return match api::login(&client, &username, &password).await {
            Ok(()) => {
                crate::app_log::info("auth", "login ok");
                Ok(())
            }
            Err(e) => {
                crate::app_log::warn("auth", format!("login failed: {}", auth_fail_label(&e)));
                Err(e)
            }
        };
    }

    let client = match ensure_sidecar(&state).await {
        Ok(client) => client,
        Err(e) => {
            crate::app_log::warn("auth", format!("login failed: {}", auth_fail_label(&e)));
            return Err(e);
        }
    };
    match client.login(&username, &password).await {
        Ok(()) => {
            crate::app_log::info("auth", "login ok");
            Ok(())
        }
        Err(e) => {
            crate::app_log::warn("auth", format!("login failed: {}", auth_fail_label(&e)));
            Err(e)
        }
    }
}

#[tauri::command]
pub async fn get_profile(state: State<'_, AppState>) -> Result<ProfileDto, AppError> {
    if use_f95_api() {
        let client = ensure_f95_api(&state).await?;
        return api::get_profile(&client).await;
    }
    let client = ensure_sidecar(&state).await?;
    client.get_profile().await
}

#[tauri::command]
pub async fn get_member_profile(
    state: State<'_, AppState>,
    user_id: String,
) -> Result<ProfileDto, AppError> {
    let client = ensure_sidecar(&state).await?;
    client.get_member_profile(&user_id).await
}

#[tauri::command]
pub async fn get_member_profile_posts(
    state: State<'_, AppState>,
    user_id: String,
    page: Option<u32>,
) -> Result<Value, AppError> {
    let client = ensure_sidecar(&state).await?;
    client
        .get_member_profile_posts(&user_id, page.unwrap_or(1))
        .await
}

#[tauri::command]
pub async fn get_member_activity(
    state: State<'_, AppState>,
    user_id: String,
    page: Option<u32>,
) -> Result<Value, AppError> {
    let client = ensure_sidecar(&state).await?;
    client.get_member_activity(&user_id, page.unwrap_or(1)).await
}

/// No-op RPC used by the frontend to pre-spawn + init the sidecar without
/// firing any network call. Combined with the sidecar's strictly-serial
/// queue, this is the only way to "warm up" the process without letting a
/// slow real RPC (which would call out to F95Zone) sit in front of the
/// user's next action.
///
/// When `USE_F95_API` is set, warms the local HTTP API via `GET /v1/health`
/// instead of spawning the Node sidecar.
#[tauri::command]
pub async fn ping_sidecar(state: State<'_, AppState>) -> Result<(), AppError> {
    if use_f95_api() {
        let client = ensure_f95_api(&state).await?;
        return api::ping_health(&client).await;
    }
    let client = ensure_sidecar(&state).await?;
    client.ping().await
}

#[tauri::command]
pub async fn is_logged_in(state: State<'_, AppState>) -> Result<bool, AppError> {
    if use_f95_api() {
        let client = ensure_f95_api(&state).await?;
        return api::is_logged_in(&client).await;
    }
    let client = ensure_sidecar(&state).await?;
    client.is_logged_in().await
}

/// True when persisted F95 session cookies exist on disk (no network call),
/// or — in HTTP mode — when `GET /v1/auth/session` reports authenticated
/// (prefer API session; still OR with the local file check).
///
/// Returns `Result` because Tauri async commands with `State` must; failures
/// probing the API fall back to the local file check rather than erroring.
#[tauri::command]
pub async fn has_local_session(state: State<'_, AppState>) -> Result<bool, AppError> {
    let local = state.session_dir.join("default.json").is_file();
    if !use_f95_api() {
        return Ok(local);
    }
    Ok(match ensure_f95_api(&state).await {
        Ok(client) => match api::get_session(&client).await {
            Ok(session) if session.authenticated => true,
            _ => local,
        },
        Err(_) => local,
    })
}

#[tauri::command]
pub async fn logout(state: State<'_, AppState>) -> Result<(), AppError> {
    crate::app_log::info("auth", "logout");
    if use_f95_api() {
        // Prefer server-side jar clear via f95-api; local teardown always follows.
        if let Ok(client) = ensure_f95_api(&state).await {
            if let Err(e) = api::logout(&client).await {
                crate::app_log::warn(
                    "auth",
                    format!("f95-api logout failed: {}", auth_fail_label(&e)),
                );
            }
        }
        let session_file = state.session_dir.join("default.json");
        let _ = std::fs::remove_file(&session_file);
        // Kill Node sidecar only if a prior non-HTTP path had started it.
        sidecar::kill(&state.sidecar).await;
        return Ok(());
    }

    // Fast path: the user wants the app to react NOW, not wait for a
    // round-trip to F95Zone. We do the local teardown synchronously
    // (kill sidecar + delete session file) and fire the F95 POST in the
    // background. If the network call fails, the local state is already
    // clean - F95 will eventually time out the session server-side too.
    //
    // Returns in ~50ms instead of waiting up to 5s for the POST.
    // Kill the sidecar - local teardown is enough for UX. The F95Zone
    // server-side session will time out on its own; we don't block on
    // POST /logout/. If the user really needs a server-side logout
    // (shared computer, etc.) they can do it via the browser.
    sidecar::kill(&state.sidecar).await;

    // Wipe the local session file directly - don't trust the sidecar's
    // cleanup, since we just killed it mid-flight. Best-effort: ENOENT
    // is fine, the user just hadn't logged in.
    let session_file = state.session_dir.join("default.json");
    let _ = std::fs::remove_file(&session_file);

    Ok(())
}
