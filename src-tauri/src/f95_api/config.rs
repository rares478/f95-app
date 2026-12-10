//! USE_F95_API flag and F95ApiConfig loading.

use std::collections::HashMap;
use std::env;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const DEFAULT_PORT: u16 = 17895;
const DEFAULT_BASE_URL: &str = "http://127.0.0.1:17895";

/// Process-wide generated API token when `F95_API_TOKEN` is unset.
static GENERATED_TOKEN: OnceLock<String> = OnceLock::new();

/// Configuration for talking to (and optionally spawning) local f95-api.
#[derive(Debug, Clone)]
pub struct F95ApiConfig {
    pub base_url: String,
    pub token: String,
    pub api_dir: PathBuf,
    pub port: u16,
}

/// True when `USE_F95_API` is a truthy value (`1` / `true` / `yes`, case-insensitive).
pub fn use_f95_api() -> bool {
    parse_flag(env::var("USE_F95_API").ok().as_deref())
}

/// Parse a truthy env-style flag. Accepts `1` / `true` / `yes` (case-insensitive).
pub fn parse_flag(value: Option<&str>) -> bool {
    match value.map(str::trim) {
        Some(v) if !v.is_empty() => matches!(
            v.to_ascii_lowercase().as_str(),
            "1" | "true" | "yes"
        ),
        _ => false,
    }
}

/// Load config from the process environment.
pub fn load_config() -> F95ApiConfig {
    let mut map = HashMap::new();
    for key in ["F95_API_TOKEN", "F95_API_DIR"] {
        if let Ok(v) = env::var(key) {
            map.insert(key.to_string(), v);
        }
    }
    config_from_map(&map)
}

/// Build config from an explicit key/value map (test helper / injectable env).
pub fn config_from_env_map(pairs: &[(&str, &str)]) -> F95ApiConfig {
    let map: HashMap<String, String> = pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect();
    config_from_map(&map)
}

fn config_from_map(map: &HashMap<String, String>) -> F95ApiConfig {
    let token = map
        .get("F95_API_TOKEN")
        .cloned()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(process_token);

    let api_dir = map
        .get("F95_API_DIR")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(default_api_dir);

    F95ApiConfig {
        base_url: DEFAULT_BASE_URL.to_string(),
        token,
        api_dir,
        port: DEFAULT_PORT,
    }
}

fn process_token() -> String {
    GENERATED_TOKEN
        .get_or_init(|| {
            let mut bytes = [0u8; 32];
            getrandom::fill(&mut bytes).expect("getrandom for F95 API token");
            hex::encode(bytes)
        })
        .clone()
}

/// Sibling `../f95-api` relative to the Cargo workspace (f95-app root).
/// Canonicalizes when the directory is present.
fn default_api_dir() -> PathBuf {
    let sibling = workspace_root().join("..").join("f95-api");
    normalize_path(&sibling)
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")))
}

fn normalize_path(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn use_f95_api_reads_truthy_env() {
        // set env in test carefully or parse helper:
        assert!(crate::f95_api::config::parse_flag(Some("1")));
        assert!(crate::f95_api::config::parse_flag(Some("true")));
        assert!(!crate::f95_api::config::parse_flag(Some("0")));
        assert!(!crate::f95_api::config::parse_flag(None));
    }

    #[test]
    fn default_base_url_is_loopback_17895() {
        let cfg = crate::f95_api::config::config_from_env_map(&[("F95_API_TOKEN", "tok")]);
        assert_eq!(cfg.base_url, "http://127.0.0.1:17895");
        assert_eq!(cfg.token, "tok");
    }

    #[test]
    fn parse_flag_accepts_yes_case_insensitive() {
        assert!(parse_flag(Some("YES")));
        assert!(parse_flag(Some("Yes")));
        assert!(parse_flag(Some("TRUE")));
        assert!(!parse_flag(Some("")));
        assert!(!parse_flag(Some("false")));
    }

    #[test]
    fn default_port_is_17895() {
        let cfg = config_from_env_map(&[("F95_API_TOKEN", "tok")]);
        assert_eq!(cfg.port, 17895);
    }

    #[test]
    fn generated_token_is_64_hex_chars_when_unset() {
        let cfg = config_from_env_map(&[]);
        assert_eq!(cfg.token.len(), 64);
        assert!(cfg.token.chars().all(|c| c.is_ascii_hexdigit()));
        // Same process → same generated token.
        let again = config_from_env_map(&[]);
        assert_eq!(cfg.token, again.token);
    }
}
