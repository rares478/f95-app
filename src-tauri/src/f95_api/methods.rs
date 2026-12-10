//! High-level f95-api method wrappers (auth, SAM, games, …).

use std::collections::BTreeMap;

use serde::Deserialize;
use serde::Serialize;

use super::client::F95ApiClient;
use crate::error::AppError;
use crate::sidecar::ProfileDto;

/// Session payload from `GET /v1/auth/session`.
#[derive(Debug, Clone, Deserialize)]
pub struct SessionDto {
    pub authenticated: bool,
    pub username: Option<String>,
    #[serde(rename = "memberId")]
    pub member_id: Option<String>,
    #[serde(rename = "updatedAt")]
    pub updated_at: Option<String>,
}

#[derive(Serialize)]
struct LoginBody<'a> {
    username: &'a str,
    password: &'a str,
}

#[derive(Deserialize)]
struct OkBody {
    #[allow(dead_code)]
    ok: bool,
}

#[derive(Deserialize)]
struct HealthBody {
    #[allow(dead_code)]
    ok: bool,
}

/// Build a minimal `ProfileDto` from f95-api session fields (no XF scrape).
pub fn profile_from_session(username: &str, member_id: Option<&str>) -> ProfileDto {
    ProfileDto {
        username: username.to_string(),
        avatar_url: None,
        alerts: 0,
        conversations: 0,
        user_id: member_id.map(|s| s.to_string()),
        profile_url: None,
        user_banner: None,
        custom_title: None,
        joined_at: None,
        last_seen: None,
        messages_count: None,
        reaction_score: None,
        trophy_points: None,
        points: None,
        ratings_received: None,
        donations: None,
        user_banners: Vec::new(),
        tags: Vec::new(),
        profile_posts: Vec::new(),
        extra_stats: BTreeMap::new(),
        activity: Vec::new(),
    }
}

/// `POST /v1/auth/login` — success ignores body beyond HTTP ok + JSON decode.
pub async fn login(client: &F95ApiClient, username: &str, password: &str) -> Result<(), AppError> {
    let _: serde_json::Value = client
        .post_json("/v1/auth/login", &LoginBody { username, password })
        .await?;
    Ok(())
}

/// `POST /v1/auth/logout`.
pub async fn logout(client: &F95ApiClient) -> Result<(), AppError> {
    let _: OkBody = client.post_json("/v1/auth/logout", &serde_json::json!({})).await?;
    Ok(())
}

/// `GET /v1/auth/session`.
pub async fn get_session(client: &F95ApiClient) -> Result<SessionDto, AppError> {
    client.get_json("/v1/auth/session").await
}

/// `GET /v1/auth/session` → `authenticated`.
pub async fn is_logged_in(client: &F95ApiClient) -> Result<bool, AppError> {
    Ok(get_session(client).await?.authenticated)
}

/// Minimal profile from session; errors if not authenticated or username missing.
pub async fn get_profile(client: &F95ApiClient) -> Result<ProfileDto, AppError> {
    let session = get_session(client).await?;
    if !session.authenticated {
        return Err(AppError::Protocol(
            "f95-api session not authenticated".into(),
        ));
    }
    let username = session.username.filter(|u| !u.is_empty()).ok_or_else(|| {
        AppError::Protocol("f95-api session missing username".into())
    })?;
    Ok(profile_from_session(
        &username,
        session.member_id.as_deref(),
    ))
}

/// `GET /v1/health` — warm-up without Node sidecar.
pub async fn ping_health(client: &F95ApiClient) -> Result<(), AppError> {
    let _: HealthBody = client.get_json("/v1/health").await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_from_session_fills_required_fields() {
        let p = profile_from_session("Alice", Some("55"));
        assert_eq!(p.username, "Alice");
        assert_eq!(p.user_id.as_deref(), Some("55"));
        assert_eq!(p.alerts, 0);
    }

    #[test]
    fn profile_from_session_defaults_empty_collections() {
        let p = profile_from_session("Bob", None);
        assert_eq!(p.conversations, 0);
        assert!(p.user_id.is_none());
        assert!(p.tags.is_empty());
        assert!(p.activity.is_empty());
        assert!(p.extra_stats.is_empty());
    }
}
