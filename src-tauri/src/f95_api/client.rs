//! HTTP client for local f95-api.

use serde::de::DeserializeOwned;
use serde::Serialize;

use super::config::F95ApiConfig;
use super::error_map::map_api_error;
use crate::error::AppError;

const TOKEN_HEADER: &str = "X-F95-Api-Token";
const REQUEST_ID_HEADER: &str = "X-Request-Id";

/// Reqwest-backed client for f95-api JSON endpoints.
pub struct F95ApiClient {
    http: reqwest::Client,
    base_url: String,
    token: String,
}

impl F95ApiClient {
    /// Build a client from loaded config (cookies enabled for session continuity).
    pub fn new(config: &F95ApiConfig) -> Result<Self, AppError> {
        let http = reqwest::Client::builder()
            .cookie_store(true)
            .build()
            .map_err(|e| AppError::Protocol(format!("f95-api client build failed: {e}")))?;
        Ok(Self {
            http,
            base_url: config.base_url.trim_end_matches('/').to_string(),
            token: config.token.clone(),
        })
    }

    /// GET `path` (relative to base_url) and deserialize JSON.
    pub async fn get_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, AppError> {
        let url = self.url(path);
        let response = self
            .http
            .get(&url)
            .header(TOKEN_HEADER, &self.token)
            .header(REQUEST_ID_HEADER, new_request_id())
            .send()
            .await
            .map_err(|e| AppError::Protocol(format!("f95-api GET {path}: {e}")))?;
        self.decode_response(response).await
    }

    /// POST JSON `body` to `path` and deserialize the JSON response.
    pub async fn post_json<T, B>(&self, path: &str, body: &B) -> Result<T, AppError>
    where
        T: DeserializeOwned,
        B: Serialize + ?Sized,
    {
        let url = self.url(path);
        let response = self
            .http
            .post(&url)
            .header(TOKEN_HEADER, &self.token)
            .header(REQUEST_ID_HEADER, new_request_id())
            .json(body)
            .send()
            .await
            .map_err(|e| AppError::Protocol(format!("f95-api POST {path}: {e}")))?;
        self.decode_response(response).await
    }

    /// DELETE `path` and deserialize the JSON response.
    pub async fn delete_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, AppError> {
        let url = self.url(path);
        let response = self
            .http
            .delete(&url)
            .header(TOKEN_HEADER, &self.token)
            .header(REQUEST_ID_HEADER, new_request_id())
            .send()
            .await
            .map_err(|e| AppError::Protocol(format!("f95-api DELETE {path}: {e}")))?;
        self.decode_response(response).await
    }

    fn url(&self, path: &str) -> String {
        let path = if path.starts_with('/') {
            path.to_string()
        } else {
            format!("/{path}")
        };
        format!("{}{path}", self.base_url)
    }

    async fn decode_response<T: DeserializeOwned>(
        &self,
        response: reqwest::Response,
    ) -> Result<T, AppError> {
        let status = response.status();
        let text = response
            .text()
            .await
            .map_err(|e| AppError::Protocol(format!("f95-api read body: {e}")))?;

        if status.is_success() {
            serde_json::from_str(&text).map_err(|e| {
                AppError::Protocol(format!("f95-api JSON decode failed: {e}; body={text}"))
            })
        } else {
            Err(map_api_error(status.as_u16(), &text))
        }
    }
}

/// RFC 4122 UUID v4 from `getrandom` (no extra crate).
fn new_request_id() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("getrandom for X-Request-Id");
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_joins_base_and_path() {
        let client = F95ApiClient {
            http: reqwest::Client::new(),
            base_url: "http://127.0.0.1:17895".to_string(),
            token: "tok".to_string(),
        };
        assert_eq!(
            client.url("/v1/health"),
            "http://127.0.0.1:17895/v1/health"
        );
        assert_eq!(client.url("v1/health"), "http://127.0.0.1:17895/v1/health");
    }

    #[test]
    fn request_id_is_uuid_shaped() {
        let id = new_request_id();
        assert_eq!(id.len(), 36);
        let parts: Vec<_> = id.split('-').collect();
        assert_eq!(parts.len(), 5);
        assert_eq!(parts[0].len(), 8);
        assert_eq!(parts[1].len(), 4);
        assert_eq!(parts[2].len(), 4);
        assert_eq!(parts[3].len(), 4);
        assert_eq!(parts[4].len(), 12);
        // Version nibble = 4
        assert_eq!(&parts[2][0..1], "4");
    }
}
