//! Spawn / attach to the local f95-api process.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::process::{Child, Command};
use tokio::sync::Mutex as AsyncMutex;

use super::client::F95ApiClient;
use super::config::F95ApiConfig;
use crate::error::AppError;

/// Default how long we wait for `/v1/health` after spawn.
pub const HEALTH_WAIT_TIMEOUT: Duration = Duration::from_secs(15);
const HEALTH_POLL_INTERVAL: Duration = Duration::from_millis(250);

/// Live handle to an attached or spawned f95-api instance.
pub struct F95ApiHandle {
    pub client: Arc<F95ApiClient>,
    child: Option<Child>,
}

impl F95ApiHandle {
    /// Kill the child process if we spawned it.
    pub fn kill_now(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.start_kill();
        }
    }
}

/// Poll `probe` until it returns `true`, or fail after `timeout`.
pub async fn wait_for_ready<F, Fut>(
    mut probe: F,
    timeout: Duration,
    interval: Duration,
) -> Result<(), AppError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = bool>,
{
    let deadline = Instant::now() + timeout;
    loop {
        if probe().await {
            return Ok(());
        }
        if Instant::now() >= deadline {
            let secs = timeout.as_secs().max(1);
            return Err(AppError::SidecarTimeout(secs));
        }
        tokio::time::sleep(interval).await;
    }
}

/// GET `{base_url}/v1/health` — true on HTTP 2xx.
pub async fn probe_health(base_url: &str) -> bool {
    let url = format!("{}/v1/health", base_url.trim_end_matches('/'));
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_secs(2))
        .build()
    else {
        return false;
    };
    match client.get(&url).send().await {
        Ok(resp) => resp.status().is_success(),
        Err(_) => false,
    }
}

/// Prefer `node dist/index.js` when built; otherwise `npm run start`.
pub fn resolve_start_command(api_dir: &Path) -> Result<(PathBuf, Vec<String>), AppError> {
    let dist_entry = api_dir.join("dist").join("index.js");
    if dist_entry.is_file() {
        return Ok((
            PathBuf::from("node"),
            vec![dist_entry.to_string_lossy().into_owned()],
        ));
    }
    let package_json = api_dir.join("package.json");
    if !package_json.is_file() {
        return Err(AppError::Other(format!(
            "f95-api not found at {} (no dist/index.js or package.json)",
            api_dir.display()
        )));
    }
    let npm = if cfg!(windows) {
        PathBuf::from("npm.cmd")
    } else {
        PathBuf::from("npm")
    };
    Ok((npm, vec!["run".into(), "start".into()]))
}

/// Spawn f95-api from `config.api_dir` with `API_TOKEN` and `PORT`.
pub fn spawn_f95_api(config: &F95ApiConfig) -> Result<Child, AppError> {
    let (program, args) = resolve_start_command(&config.api_dir)?;
    let mut cmd = Command::new(&program);
    cmd.args(&args)
        .current_dir(&config.api_dir)
        .env("API_TOKEN", &config.token)
        .env("PORT", config.port.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);

    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    cmd.spawn().map_err(|e| {
        AppError::Other(format!(
            "failed to spawn f95-api ({program:?} {args:?}) in {}: {e}",
            config.api_dir.display()
        ))
    })
}

/// Attach to an already-running API or spawn one and wait for health.
pub async fn start_or_attach(config: &F95ApiConfig) -> Result<F95ApiHandle, AppError> {
    let client = Arc::new(F95ApiClient::new(config)?);

    if probe_health(&config.base_url).await {
        return Ok(F95ApiHandle {
            client,
            child: None,
        });
    }

    let child = spawn_f95_api(config)?;
    let base_url = config.base_url.clone();
    wait_for_ready(
        || {
            let base_url = base_url.clone();
            async move { probe_health(&base_url).await }
        },
        HEALTH_WAIT_TIMEOUT,
        HEALTH_POLL_INTERVAL,
    )
    .await
    .map_err(|e| match e {
        AppError::SidecarTimeout(s) => AppError::Protocol(format!(
            "f95-api health check timed out after {s}s at {}/v1/health",
            config.base_url.trim_end_matches('/')
        )),
        other => other,
    })?;

    Ok(F95ApiHandle {
        client,
        child: Some(child),
    })
}

/// Ensure a live client is stored on `slot` (spawn once, reuse thereafter).
pub async fn ensure(
    slot: &AsyncMutex<Option<F95ApiHandle>>,
    config: &F95ApiConfig,
) -> Result<Arc<F95ApiClient>, AppError> {
    let mut guard = slot.lock().await;
    if let Some(existing) = guard.as_ref() {
        return Ok(existing.client.clone());
    }
    let handle = start_or_attach(config).await?;
    let client = handle.client.clone();
    *guard = Some(handle);
    Ok(client)
}

/// Best-effort kill of a spawned child (for exit hooks that cannot await).
pub fn kill_try_lock(slot: &AsyncMutex<Option<F95ApiHandle>>) {
    if let Ok(mut guard) = slot.try_lock() {
        if let Some(mut handle) = guard.take() {
            handle.kill_now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    #[tokio::test]
    async fn wait_for_ready_succeeds_on_first_probe() {
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_c = calls.clone();
        wait_for_ready(
            || {
                let calls_c = calls_c.clone();
                async move {
                    calls_c.fetch_add(1, Ordering::SeqCst);
                    true
                }
            },
            Duration::from_millis(200),
            Duration::from_millis(10),
        )
        .await
        .expect("first probe should succeed");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn wait_for_ready_retries_until_probe_ok() {
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_c = calls.clone();
        wait_for_ready(
            || {
                let calls_c = calls_c.clone();
                async move {
                    let n = calls_c.fetch_add(1, Ordering::SeqCst) + 1;
                    n >= 3
                }
            },
            Duration::from_millis(500),
            Duration::from_millis(5),
        )
        .await
        .expect("probe should succeed on 3rd attempt");
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn wait_for_ready_times_out_when_probe_never_ok() {
        let err = wait_for_ready(
            || async { false },
            Duration::from_millis(40),
            Duration::from_millis(10),
        )
        .await
        .expect_err("should time out");
        match err {
            crate::error::AppError::SidecarTimeout(secs) => assert!(secs >= 1),
            crate::error::AppError::Protocol(msg) => {
                assert!(
                    msg.to_ascii_lowercase().contains("timeout")
                        || msg.to_ascii_lowercase().contains("health"),
                    "unexpected protocol message: {msg}"
                );
            }
            other => panic!("unexpected error variant: {other:?}"),
        }
    }

    #[test]
    fn resolve_start_prefers_dist_when_present() {
        let tmp = std::env::temp_dir().join(format!(
            "f95-api-resolve-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("dist")).unwrap();
        std::fs::write(tmp.join("dist").join("index.js"), "console.log(1)").unwrap();
        let (prog, args) = resolve_start_command(&tmp).unwrap();
        assert_eq!(prog, PathBuf::from("node"));
        assert_eq!(args.len(), 1);
        assert!(args[0].ends_with("index.js") || args[0].contains("index.js"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn resolve_start_falls_back_to_npm_when_no_dist() {
        let tmp = std::env::temp_dir().join(format!(
            "f95-api-npm-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(tmp.join("package.json"), r#"{"name":"x"}"#).unwrap();
        let (prog, args) = resolve_start_command(&tmp).unwrap();
        if cfg!(windows) {
            assert_eq!(prog, PathBuf::from("npm.cmd"));
        } else {
            assert_eq!(prog, PathBuf::from("npm"));
        }
        assert_eq!(args, vec!["run".to_string(), "start".to_string()]);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
