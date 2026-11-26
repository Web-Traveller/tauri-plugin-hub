use crate::config::OfflinePolicy;
use crate::storage::{LicenseInfo, LicenseStatus, PersistedHubState};
use chrono::{DateTime, Duration, Utc};

/// Result of evaluating local state against offline grace & clock-tampering policies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyEvaluation {
    pub allowed: bool,
    pub block_reason: Option<String>,
    pub block_code: Option<String>,
    pub clock_tampered: bool,
}

/// Updates the monotonic `last_seen_utc` watermark and evaluates offline & license rules.
pub fn evaluate_local_policy(
    state: &mut PersistedHubState,
    policy: &OfflinePolicy,
    now: DateTime<Utc>,
) -> PolicyEvaluation {
    // 1. Monotonic clock-rollback check
    if let Some(last_seen) = state.last_seen_utc {
        let tolerance = Duration::seconds(policy.clock_rollback_tolerance_secs.max(0));
        if now + tolerance < last_seen {
            state.clock_tampered = true;
            return PolicyEvaluation {
                allowed: false,
                block_reason: Some("System clock rollback detected. Connect to the internet to re-verify.".into()),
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

    // 2. Explicit remote or local block
    if !state.allowed {
        return PolicyEvaluation {
            allowed: false,
            block_reason: state.block_reason.clone(),
            block_code: state.block_code.clone().or_else(|| Some("DEVICE_BLOCKED".into())),
            clock_tampered: false,
        };
    }

    // 3. Offline grace period check (only if configured and we have synced before)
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

    // 4. Local license expiry check (if a license is present)
    if let Some(ref mut lic) = state.license {
        if is_license_expired(lic, now) {
            lic.status = LicenseStatus::Expired;
        }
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

        // 2 hours in the past -> flagged
        let past = now - Duration::hours(2);
        let eval = evaluate_local_policy(&mut state, &policy, past);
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

        let eval = evaluate_local_policy(&mut state, &policy, now);
        assert!(!eval.allowed);
        assert_eq!(eval.block_code.as_deref(), Some("OFFLINE_GRACE_EXCEEDED"));
    }

    #[test]
    fn marks_expired_license() {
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
        });

        let eval = evaluate_local_policy(&mut state, &OfflinePolicy::default(), now);
        assert!(eval.allowed);
        assert_eq!(state.license.as_ref().unwrap().status, LicenseStatus::Expired);
    }
}
