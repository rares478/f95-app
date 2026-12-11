use super::state::{ensure_f95_api, ensure_sidecar, AppState, ProfileDto};
use crate::error::AppError;
use crate::f95_api::{config::use_f95_api, methods as api};
use crate::sidecar;
use reqwest::Url;
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;
use tauri::{AppHandle, Manager, State, WebviewUrl, WebviewWindowBuilder};

const F95_LOGIN_WINDOW: &str = "f95-api-login";
const F95_LOGIN_URL: &str = "https://f95zone.to/login/";
const F95_ORIGIN: &str = "https://f95zone.to/";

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

fn merge_cookie_pairs(out: &mut HashMap<String, String>, cookies: &[tauri::webview::Cookie<'_>]) {
    for c in cookies {
        out.insert(c.name().to_string(), c.value().to_string());
    }
}

fn collect_f95_cookie_header(window: &tauri::WebviewWindow) -> Option<String> {
    let mut pairs: HashMap<String, String> = HashMap::new();

    if let Ok(all) = window.cookies() {
        for c in &all {
            let domain = c.domain().unwrap_or("");
            if domain.contains("f95zone") {
                merge_cookie_pairs(&mut pairs, std::slice::from_ref(c));
            }
        }
    }

    if let Ok(url) = Url::parse(F95_ORIGIN) {
        if let Ok(list) = window.cookies_for_url(url) {
            merge_cookie_pairs(&mut pairs, &list);
        }
    }

    if !pairs.contains_key("xf_user") {
        return None;
    }

    Some(
        pairs
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; "),
    )
}

fn prefillscript(username: &str, password: &str) -> String {
    // Prefill credentials into the remade XF login form; user still completes Turnstile.
    let user = serde_json::to_string(username).unwrap_or_else(|_| "\"\"".into());
    let pass = serde_json::to_string(password).unwrap_or_else(|_| "\"\"".into());
    format!(
        r#"
(() => {{
  const user = {user};
  const pass = {pass};
  function fill() {{
    const login = document.querySelector('input[name="login"]');
    const password = document.querySelector('input[name="password"]');
    if (login && user && !login.value) {{
      login.value = user;
      login.dispatchEvent(new Event('input', {{ bubbles: true }}));
    }}
    if (password && pass && !password.value) {{
      password.value = pass;
      password.dispatchEvent(new Event('input', {{ bubbles: true }}));
    }}
  }}
  fill();
  setInterval(fill, 800);
}})();
"#
    )
}

async fn login_via_f95_webview(
    app: AppHandle,
    state: &AppState,
    username: &str,
    password: &str,
) -> Result<(), AppError> {
    let client = ensure_f95_api(state).await?;

    if let Some(existing) = app.get_webview_window(F95_LOGIN_WINDOW) {
        let _ = existing.close();
        // Give WebView2 a beat to tear down before recreating the label.
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    let external = Url::parse(F95_LOGIN_URL).map_err(|e| {
        AppError::Protocol(format!("invalid F95 login URL: {e}"))
    })?;

    let window = WebviewWindowBuilder::new(
        &app,
        F95_LOGIN_WINDOW,
        WebviewUrl::External(external),
    )
    .title("F95zone — log in")
    .inner_size(520.0, 720.0)
    .min_inner_size(420.0, 520.0)
    .center()
    .decorations(true)
    .resizable(true)
    .initialization_script(prefillscript(username, password))
    .build()
    .map_err(|e| AppError::Protocol(format!("failed to open F95 login window: {e}")))?;

    let _ = window.show();
    let _ = window.set_focus();

    crate::app_log::info(
        "auth",
        "opened F95 login webview (Turnstile must be completed in-window)",
    );

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5 * 60);
    let mut last_err: Option<AppError> = None;

    while tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(750)).await;

        if app.get_webview_window(F95_LOGIN_WINDOW).is_none() {
            return Err(AppError::Protocol(
                "F95 login window closed before login completed".into(),
            ));
        }

        let Some(header) = collect_f95_cookie_header(&window) else {
            continue;
        };

        match api::import_cookies(&client, &header).await {
            Ok(()) => {
                crate::app_log::info("auth", "login ok (webview cookie import)");
                if let Some(win) = app.get_webview_window(F95_LOGIN_WINDOW) {
                    let _ = win.close();
                }
                return Ok(());
            }
            Err(e) => {
                // Cookies may appear before XF finishes setting identity; keep polling
                // unless the window vanished.
                last_err = Some(e);
            }
        }
    }

    if let Some(win) = app.get_webview_window(F95_LOGIN_WINDOW) {
        let _ = win.close();
    }

    Err(last_err.unwrap_or_else(|| {
        AppError::Protocol("timed out waiting for F95 login in browser window".into())
    }))
}

#[tauri::command]
pub async fn login(
    app: AppHandle,
    state: State<'_, AppState>,
    username: String,
    password: String,
) -> Result<(), AppError> {
    if use_f95_api() {
        return match login_via_f95_webview(app, &state, &username, &password).await {
            Ok(()) => Ok(()),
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
