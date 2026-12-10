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

const SAM_SCALAR_KEYS: &[&str] = &[
    "category", "page", "rows", "sort", "order", "search", "tagtype",
];
const SAM_ARRAY_KEYS: &[&str] = &["prefixes", "noprefixes", "tags", "notags"];

/// Percent-encode a query component (`application/x-www-form-urlencoded` style).
fn encode_query_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char);
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn push_query_pair(buf: &mut String, key: &str, value: &str) {
    if !buf.is_empty() {
        buf.push('&');
    }
    buf.push_str(key);
    buf.push('=');
    buf.push_str(&encode_query_component(value));
}

fn scalar_to_query_str(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::Null => None,
        serde_json::Value::String(s) => {
            let t = s.trim();
            if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            }
        }
        serde_json::Value::Number(n) => Some(n.to_string()),
        serde_json::Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// Build query string for `GET /v1/sam/list` from a SamFilters-shaped JSON object.
///
/// Array fields use `key[]=id` (accepted by f95-api alongside bare `key=`).
pub fn sam_filters_query(filters: &serde_json::Value) -> String {
    let mut q = String::new();
    let obj = match filters.as_object() {
        Some(o) => o,
        None => return q,
    };

    for key in SAM_SCALAR_KEYS {
        if let Some(v) = obj.get(*key) {
            if let Some(s) = scalar_to_query_str(v) {
                push_query_pair(&mut q, key, &s);
            }
        }
    }

    for key in SAM_ARRAY_KEYS {
        let Some(arr) = obj.get(*key).and_then(|v| v.as_array()) else {
            continue;
        };
        let bracket_key = format!("{key}[]");
        for item in arr {
            if let Some(s) = scalar_to_query_str(item) {
                push_query_pair(&mut q, &bracket_key, &s);
            }
        }
    }

    q
}

/// `GET /v1/sam/list?...` — pass-through JSON `Value` (SamPage-shaped).
pub async fn sam_list(
    client: &F95ApiClient,
    filters: &serde_json::Value,
) -> Result<serde_json::Value, AppError> {
    let q = sam_filters_query(filters);
    let path = if q.is_empty() {
        "/v1/sam/list".to_string()
    } else {
        format!("/v1/sam/list?{q}")
    };
    client.get_json(&path).await
}

/// `GET /v1/sam/options?category=...` — pass-through JSON `Value`.
pub async fn sam_options(
    client: &F95ApiClient,
    category: &str,
) -> Result<serde_json::Value, AppError> {
    let cat = if category.trim().is_empty() {
        "games"
    } else {
        category.trim()
    };
    let path = format!(
        "/v1/sam/options?category={}",
        encode_query_component(cat)
    );
    client.get_json(&path).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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

    #[test]
    fn sam_filters_query_serializes_scalars_and_tag_arrays() {
        let filters = json!({
            "category": "games",
            "page": 2,
            "rows": 30,
            "sort": "likes",
            "order": "desc",
            "search": "hello world",
            "tagtype": "and",
            "tags": [11, 22],
            "notags": [33],
            "prefixes": [101, 102],
            "noprefixes": [201],
        });
        let q = sam_filters_query(&filters);
        assert!(q.contains("category=games"), "q={q}");
        assert!(q.contains("page=2"), "q={q}");
        assert!(q.contains("rows=30"), "q={q}");
        assert!(q.contains("sort=likes"), "q={q}");
        assert!(q.contains("order=desc"), "q={q}");
        assert!(q.contains("search=hello+world") || q.contains("search=hello%20world"), "q={q}");
        assert!(q.contains("tagtype=and"), "q={q}");
        assert!(q.contains("tags[]=11") || q.contains("tags=11"), "q={q}");
        assert!(q.contains("tags[]=22") || q.contains("tags=22"), "q={q}");
        assert!(q.contains("notags[]=33") || q.contains("notags=33"), "q={q}");
        assert!(q.contains("prefixes[]=101") || q.contains("prefixes=101"), "q={q}");
        assert!(q.contains("prefixes[]=102") || q.contains("prefixes=102"), "q={q}");
        assert!(q.contains("noprefixes[]=201") || q.contains("noprefixes=201"), "q={q}");
    }

    #[test]
    fn sam_filters_query_skips_empty_and_null() {
        let filters = json!({
            "category": "mods",
            "search": "",
            "tags": [],
            "page": null,
        });
        let q = sam_filters_query(&filters);
        assert_eq!(q, "category=mods");
    }
}
