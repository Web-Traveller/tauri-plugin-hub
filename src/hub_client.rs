use crate::config::{HubConfig, HubTransport};
use crate::error::{PluginError, PluginResult};
use crate::storage::{Announcement, LicenseInfo};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::future::Future;
use std::time::Duration;

#[derive(Debug, Clone, Serialize)]
pub struct HeartbeatRequest {
    pub app_id: String,
    pub app_name: String,
    pub app_version: String,
    pub channel: String,
    pub workstation_id: String,
    pub os_info: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub license_key: Option<String>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub metadata: HashMap<String, Value>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct HeartbeatResponse {
    #[serde(default = "default_true")]
    pub allowed: bool,
    #[serde(default)]
    pub block_reason: Option<String>,
    #[serde(default)]
    pub block_code: Option<String>,
    #[serde(default)]
    pub latest_version: Option<String>,
    #[serde(default)]
    pub min_supported_version: Option<String>,
    #[serde(default)]
    pub launch_count: Option<u64>,
    #[serde(default)]
    pub license: Option<LicenseInfo>,
    #[serde(default)]
    pub announcement: Option<Announcement>,
    #[serde(default)]
    pub remote_config: HashMap<String, Value>,
}

impl Default for HeartbeatResponse {
    fn default() -> Self {
        Self {
            allowed: true,
            block_reason: None,
            block_code: None,
            latest_version: None,
            min_supported_version: None,
            launch_count: None,
            license: None,
            announcement: None,
            remote_config: HashMap::new(),
        }
    }
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize)]
pub struct LicenseActionRequest {
    pub app_id: String,
    pub workstation_id: String,
    pub license_key: String,
    pub os_info: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LicenseActionResponse {
    pub valid: bool,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub license: Option<LicenseInfo>,
}

/// Builds a reusable `reqwest::Client` with the configured timeout.
pub fn build_http_client(timeout_secs: u64) -> PluginResult<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_secs.max(1)))
        .user_agent(concat!("tauri-plugin-hub/", env!("CARGO_PKG_VERSION")))
        .build()?)
}

fn validate_transport_url(url: &str, allow_insecure_http: bool) -> PluginResult<()> {
    let trimmed = url.trim().to_ascii_lowercase();
    if trimmed.starts_with("https://") {
        return Ok(());
    }
    if allow_insecure_http && trimmed.starts_with("http://") {
        return Ok(());
    }
    Err(PluginError::Config(format!(
        "Insecure or invalid transport URL '{url}'. HTTPS is required in release builds."
    )))
}

async fn with_retries<T, F, Fut>(max_retries: u32, mut op: F) -> PluginResult<T>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = PluginResult<T>>,
{
    let max_attempts = max_retries.saturating_add(1);
    let mut last_err: Option<PluginError> = None;

    for attempt in 0..max_attempts {
        if attempt > 0 {
            let delay_ms = 350_u64.saturating_mul(1_u64 << attempt.min(5));
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
        }

        match op().await {
            Ok(val) => return Ok(val),
            Err(err) => {
                let retryable = match &err {
                    PluginError::Http(_) => true,
                    PluginError::Server { status, .. } => *status >= 500 || *status == 429,
                    _ => false,
                };
                last_err = Some(err);
                if !retryable {
                    break;
                }
            }
        }
    }

    Err(last_err.unwrap_or_else(|| PluginError::Config("Unknown transport error".into())))
}

/// Sends a heartbeat using the configured transport with exponential backoff retries.
pub async fn send_heartbeat(
    client: &reqwest::Client,
    config: &HubConfig,
    payload: &HeartbeatRequest,
) -> PluginResult<Option<HeartbeatResponse>> {
    let Some(ref transport) = config.transport else {
        return Ok(None);
    };

    let resp = with_retries(config.max_retries, || {
        dispatch_heartbeat(client, transport, config.allow_insecure_http, payload)
    })
    .await?;

    Ok(Some(resp))
}

/// Activates or deactivates a license key via the REST transport with retries.
pub async fn send_license_action(
    client: &reqwest::Client,
    config: &HubConfig,
    action: &str,
    payload: &LicenseActionRequest,
) -> PluginResult<LicenseActionResponse> {
    let Some(ref transport) = config.transport else {
        return Err(PluginError::Config("Hub transport is not configured".into()));
    };

    match transport {
        HubTransport::Rest {
            base_url,
            api_key,
            extra_headers,
        } => {
            validate_transport_url(base_url, config.allow_insecure_http)?;
            let url = format!("{}/license/{}", base_url.trim_end_matches('/'), action);

            with_retries(config.max_retries, || async {
                let mut req = client.post(&url).json(payload);
                if let Some(key) = api_key {
                    req = req.bearer_auth(key);
                }
                for (k, v) in extra_headers {
                    req = req.header(k, v);
                }
                let res = req.send().await?;
                let status = res.status();
                if !status.is_success() {
                    let msg = res.text().await.unwrap_or_default();
                    return Err(PluginError::Server {
                        status: status.as_u16(),
                        message: msg,
                    });
                }
                Ok(res.json::<LicenseActionResponse>().await?)
            })
            .await
        }
        #[allow(deprecated)]
        HubTransport::NeonSql { .. } => Err(PluginError::Config(
            "License activation requires HubTransport::Rest".into(),
        )),
    }
}

async fn dispatch_heartbeat(
    client: &reqwest::Client,
    transport: &HubTransport,
    allow_insecure_http: bool,
    payload: &HeartbeatRequest,
) -> PluginResult<HeartbeatResponse> {
    match transport {
        HubTransport::Rest {
            base_url,
            api_key,
            extra_headers,
        } => {
            validate_transport_url(base_url, allow_insecure_http)?;
            let url = format!("{}/heartbeat", base_url.trim_end_matches('/'));
            let mut req = client.post(&url).json(payload);
            if let Some(key) = api_key {
                req = req.bearer_auth(key);
            }
            for (k, v) in extra_headers {
                req = req.header(k, v);
            }
            let res = req.send().await?;
            let status = res.status();
            if !status.is_success() {
                let msg = res.text().await.unwrap_or_default();
                return Err(PluginError::Server {
                    status: status.as_u16(),
                    message: msg,
                });
            }
            Ok(res.json::<HeartbeatResponse>().await?)
        }

        #[allow(deprecated)]
        HubTransport::NeonSql {
            endpoint,
            connection_string,
            heartbeat_function,
        } => {
            validate_transport_url(endpoint, allow_insecure_http)?;
            let fn_name: String = heartbeat_function
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            let query = format!("SELECT {fn_name}($1, $2, $3, $4, $5) AS result");
            let params = vec![
                payload.app_id.as_str(),
                payload.license_key.as_deref().unwrap_or(""),
                payload.workstation_id.as_str(),
                payload.app_version.as_str(),
                payload.os_info.as_str(),
            ];

            let res = client
                .post(endpoint)
                .header("Content-Type", "application/json")
                .header("Neon-Connection-String", connection_string)
                .json(&json!({ "query": query, "params": params }))
                .send()
                .await?;

            let status = res.status();
            if !status.is_success() {
                let msg = res.text().await.unwrap_or_default();
                return Err(PluginError::Server {
                    status: status.as_u16(),
                    message: msg,
                });
            }

            let body: Value = res.json().await?;
            parse_neon_heartbeat_body(&body)
        }
    }
}

/// Parses Neon SQL HTTP response `{ rows: [{ result: ... }] }` into `HeartbeatResponse`.
/// Fails closed on malformed payloads instead of silently returning `allowed: true`.
pub fn parse_neon_heartbeat_body(body: &Value) -> PluginResult<HeartbeatResponse> {
    let raw = body
        .get("rows")
        .and_then(|r| r.as_array())
        .and_then(|arr| arr.first())
        .and_then(|row| {
            row.get("result")
                .or_else(|| row.as_object().and_then(|m| m.values().next()))
        })
        .cloned()
        .ok_or_else(|| PluginError::Server {
            status: 502,
            message: "Neon heartbeat response missing rows/result".into(),
        })?;

    match raw {
        Value::String(s) => Ok(serde_json::from_str::<HeartbeatResponse>(&s)?),
        val @ Value::Object(_) => Ok(serde_json::from_value::<HeartbeatResponse>(val)?),
        _ => Err(PluginError::Server {
            status: 502,
            message: "Unexpected Neon heartbeat result type".into(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_neon_object_and_json_string_responses() {
        let obj_body = json!({
            "rows": [{
                "result": {
                    "allowed": false,
                    "block_reason": "Payment overdue",
                    "latest_version": "1.2.0",
                    "launch_count": 7
                }
            }]
        });
        let parsed = parse_neon_heartbeat_body(&obj_body).unwrap();
        assert!(!parsed.allowed);
        assert_eq!(parsed.block_reason.as_deref(), Some("Payment overdue"));
        assert_eq!(parsed.latest_version.as_deref(), Some("1.2.0"));
        assert_eq!(parsed.launch_count, Some(7));

        let str_body = json!({
            "rows": [{
                "record_heartbeat": "{\"allowed\":true,\"latest_version\":\"2.0.0\",\"launch_count\":3}"
            }]
        });
        let parsed_str = parse_neon_heartbeat_body(&str_body).unwrap();
        assert!(parsed_str.allowed);
        assert_eq!(parsed_str.latest_version.as_deref(), Some("2.0.0"));
        assert_eq!(parsed_str.launch_count, Some(3));
    }

    #[test]
    fn neon_parse_fails_closed_on_malformed_body() {
        let bad = json!({ "rows": [{ "result": "{not-json" }] });
        assert!(parse_neon_heartbeat_body(&bad).is_err());
        let empty = json!({});
        assert!(parse_neon_heartbeat_body(&empty).is_err());
    }

    #[test]
    fn rejects_insecure_http_when_disallowed() {
        assert!(validate_transport_url("https://hub.example.com/v1", false).is_ok());
        assert!(validate_transport_url("http://hub.example.com/v1", false).is_err());
        assert!(validate_transport_url("http://127.0.0.1:4789/v1", true).is_ok());
    }
}
