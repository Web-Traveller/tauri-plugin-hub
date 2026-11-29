use crate::config::OfflinePolicy;
use crate::crypto::verify_ed25519_b64;
use crate::error::{PluginError, PluginResult};
use crate::storage::{LicenseInfo, LicenseStatus, PersistedHubState};
use chrono::{DateTime, Duration, Utc};
use std::cmp::Ordering;

/// Result of evaluating local state against offline grace, version, license & clock-tampering policies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyEvaluation {
    pub allowed: bool,
    pub block_reason: Option<String>,
    pub block_code: Option<String>,
    pub clock_tampered: bool,
}

/// Compares two semver-like version strings (`"1.2.3"` vs `"v1.10.0"`).
pub fn compare_semver(a: &str, b: &str) -> Ordering {
    let parse = |s: &str| -> Vec<u64> {
        s.trim()
            .trim_start_matches(|c: char| c == 'v' || c == 'V')
            .split(['.', '-', '+'])
            .take(3)
            .map(|part| part.parse::<u64>().unwrap_or(0))
            .collect()
    };
    let pa = parse(a);
    let pb = parse(b);
    let len = pa.len().max(pb.len());
    for i in 0..len {
        let va = pa.get(i).copied().unwrap_or(0);
        let vb = pb.get(i).copied().unwrap_or(0);
        match va.cmp(&vb) {
            Ordering::Equal => continue,
            ord => return ord,
        }
    }
    Ordering::Equal
}

/// Canonical message format signed by the Hub server for `LicenseInfo`.
/// Format: `"{app_id}|{workstation_id}|{key}|{status}|{plan}|{expires_at}|{features}"`
pub fn canonical_license_message(app_id: &str, workstation_id: &str, lic: &LicenseInfo) -> String {
    let status = match lic.status {
        LicenseStatus::None => "none",
        LicenseStatus::Trial => "trial",
        LicenseStatus::Active => "active",
        LicenseStatus::Expired => "expired",
        LicenseStatus::Revoked => "revoked",
    };
    let plan = lic.plan.as_deref().unwrap_or("");
    let exp = lic.expires_at.map(|t| t.to_rfc3339()).unwrap_or_default();
    let features = lic.features.join(",");
    format!(
        "{app_id}|{workstation_id}|{}|{status}|{plan}|{exp}|{features}",
        lic.key
    )
}

/// Verifies license signature (if `signing_public_key` is configured) and `allowed_apps` scope.
pub fn validate_license_for_app(
    app_id: &str,
    workstation_id: &str,
    lic: &LicenseInfo,
    signing_public_key: Option<&str>,
) -> PluginResult<()> {
    if !lic.allowed_apps.is_empty() && !lic.allowed_apps.iter().any(|a| a == app_id || a == "*") {
        return Err(PluginError::License(format!(
            "License is not valid for app '{app_id}'"
        )));
    }

    if let Some(pk) = signing_public_key {
        let sig = lic.signature.as_deref().ok_or_else(|| {
            PluginError::License("Missing cryptographic signature on license".into())
        })?;
        let msg = canonical_license_message(app_id, workstation_id, lic);
        verify_ed25519_b64(pk, msg.as_bytes(), sig)?;
    }

    Ok(())
}

/// Updates the monotonic `last_seen_utc` watermark and evaluates offline, version & license rules.
pub fn evaluate_local_policy(
    state: &mut PersistedHubState,
    policy: &OfflinePolicy,
    now: DateTime<Utc>,
    app_version: &str,
    require_active_license: bool,
) -> PolicyEvaluation {
    // 1. Monotonic clock-rollback check
    if let Some(last_seen) = state.last_seen_utc {
        let tolerance = Duration::seconds(policy.clock_rollback_tolerance_secs.max(0));
        if now + tolerance < last_seen {
            state.clock_tampered = true;
            return PolicyEvaluation {
                allowed: false,
                block_reason: Some(
                    "System clock rollback detected. Connect to the internet to re-verify.".into(),
                ),
                block_code: Some("CLOCK_TAMPERED".into()),
                clock_tampered: true,
            };
        }
    }

    if state.last_seen_utc.map_or(true, |prev| now > prev) {
        state.last_seen_utc = Some(now);
    }

    if state.clock_tampered {
        return PolicyEvaluation {
            allowed: false,
            block_reason: Some("Clock verification required. Please connect to the internet.".into()),
            block_code: Some("CLOCK_TAMPERED".into()),
            clock_tampered: true,
        };
    }

    // 2. Explicit remote, tamper, or local block
    if !state.allowed {
        return PolicyEvaluation {
            allowed: false,
            block_reason: state.block_reason.clone(),
            block_code: state.block_code.clone().or_else(|| Some("DEVICE_BLOCKED".into())),
            clock_tampered: false,
        };
    }

    // 3. Minimum supported version enforcement in Rust
    if let Some(ref min_ver) = state.min_supported_version {
        if !min_ver.trim().is_empty()
            && !app_version.trim().is_empty()
            && compare_semver(app_version, min_ver) == Ordering::Less
        {
            return PolicyEvaluation {
                allowed: false,
                block_reason: Some(format!(
                    "Version {app_version} is no longer supported. Please update to {min_ver} or newer."
                )),
                block_code: Some("UPDATE_REQUIRED".into()),
                clock_tampered: false,
            };
        }
    }

    // 4. Offline grace period check (only if configured and we have synced before)
    if let (Some(grace_days), Some(last_sync)) = (policy.grace_period_days, state.last_sync_utc) {
        let grace = Duration::days(i64::from(grace_days));
        if now - last_sync > grace {
            return PolicyEvaluation {
                allowed: false,
                block_reason: Some(format!(
                    "Offline grace period ({} days) exceeded. Connect to the internet to verify.",
                    grace_days
                )),
                block_code: Some("OFFLINE_GRACE_EXCEEDED".into()),
                clock_tampered: false,
            };
        }
    }

    // 5. Local license expiry check
    if let Some(ref mut lic) = state.license {
        if is_license_expired(lic, now) {
            lic.status = LicenseStatus::Expired;
        }
        if require_active_license
            && !matches!(lic.status, LicenseStatus::Active | LicenseStatus::Trial)
        {
            return PolicyEvaluation {
                allowed: false,
                block_reason: Some("Your license has expired or is inactive.".into()),
                block_code: Some("LICENSE_EXPIRED".into()),
                clock_tampered: false,
            };
        }
    } else if require_active_license {
        return PolicyEvaluation {
            allowed: false,
            block_reason: Some("An active license is required to use this application.".into()),
            block_code: Some("LICENSE_REQUIRED".into()),
            clock_tampered: false,
        };
    }

    PolicyEvaluation {
        allowed: true,
        block_reason: None,
        block_code: None,
        clock_tampered: false,
    }
}

pub fn is_license_expired(license: &LicenseInfo, now: DateTime<Utc>) -> bool {
    match license.expires_at {
        Some(exp) => now >= exp,
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_clock_rollback_beyond_tolerance() {
        let now = Utc::now();
        let mut state = PersistedHubState::default();
        state.last_seen_utc = Some(now);

        let policy = OfflinePolicy {
            grace_period_days: None,
            clock_rollback_tolerance_secs: 60,
        };

        let past = now - Duration::hours(2);
        let eval = evaluate_local_policy(&mut state, &policy, past, "1.0.0", false);
        assert!(!eval.allowed);
        assert!(eval.clock_tampered);
        assert_eq!(eval.block_code.as_deref(), Some("CLOCK_TAMPERED"));
    }

    #[test]
    fn enforces_offline_grace_period() {
        let now = Utc::now();
        let mut state = PersistedHubState::default();
        state.last_sync_utc = Some(now - Duration::days(10));

        let policy = OfflinePolicy {
            grace_period_days: Some(7),
            clock_rollback_tolerance_secs: 300,
        };

        let eval = evaluate_local_policy(&mut state, &policy, now, "1.0.0", false);
        assert!(!eval.allowed);
        assert_eq!(eval.block_code.as_deref(), Some("OFFLINE_GRACE_EXCEEDED"));
    }

    #[test]
    fn enforces_min_supported_version() {
        let now = Utc::now();
        let mut state = PersistedHubState::default();
        state.min_supported_version = Some("2.0.0".into());

        let eval = evaluate_local_policy(&mut state, &OfflinePolicy::default(), now, "1.9.5", false);
        assert!(!eval.allowed);
        assert_eq!(eval.block_code.as_deref(), Some("UPDATE_REQUIRED"));
    }

    #[test]
    fn marks_expired_license_and_optionally_blocks() {
        let now = Utc::now();
        let mut state = PersistedHubState::default();
        state.license = Some(LicenseInfo {
            key: "KEY-123".into(),
            status: LicenseStatus::Active,
            plan: Some("pro".into()),
            features: vec!["sync".into()],
            expires_at: Some(now - Duration::minutes(1)),
            max_devices: Some(2),
            holder_name: None,
            allowed_apps: vec![],
            signature: None,
        });

        let eval_soft = evaluate_local_policy(&mut state, &OfflinePolicy::default(), now, "1.0.0", false);
        assert!(eval_soft.allowed);
        assert_eq!(state.license.as_ref().unwrap().status, LicenseStatus::Expired);

        let eval_strict = evaluate_local_policy(&mut state, &OfflinePolicy::default(), now, "1.0.0", true);
        assert!(!eval_strict.allowed);
        assert_eq!(eval_strict.block_code.as_deref(), Some("LICENSE_EXPIRED"));
    }

    #[test]
    fn validates_allowed_apps_and_ed25519_license_signature() {
        use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
        use ed25519_dalek::{Signer, SigningKey};

        let signing_key = SigningKey::from_bytes(&[9u8; 32]);
        let pub_b64 = B64.encode(signing_key.verifying_key().to_bytes());

        let mut lic = LicenseInfo {
            key: "PRO-1".into(),
            status: LicenseStatus::Active,
            plan: Some("pro".into()),
            features: vec!["sync".into()],
            expires_at: None,
            max_devices: Some(2),
            holder_name: None,
            allowed_apps: vec!["desklog".into()],
            signature: None,
        };

        let msg = canonical_license_message("desklog", "ws-1", &lic);
        lic.signature = Some(B64.encode(signing_key.sign(msg.as_bytes()).to_bytes()));

        assert!(validate_license_for_app("desklog", "ws-1", &lic, Some(&pub_b64)).is_ok());
        assert!(validate_license_for_app("other-app", "ws-1", &lic, Some(&pub_b64)).is_err());
        assert!(validate_license_for_app("desklog", "ws-2", &lic, Some(&pub_b64)).is_err());
    }
}
