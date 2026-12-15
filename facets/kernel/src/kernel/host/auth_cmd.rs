//! `auth::require_recent_mfa`: a plugin asks that the person gave their second factor just now before it does
//! something sensitive. Refused, the call answers `403` and the web app asks for a code and tries again.

use serde_json::{Value as JsonValue, json};

use super::context::PluginHostContext;
use super::error::HostError;
use crate::access::mfa::RECENT_MFA_SECS;

/// The longest a plugin may let a factor count.
const MAX_AGE_SECS: i64 = 3600;

pub fn require_recent_mfa(ctx: &PluginHostContext, payload: &JsonValue) -> Result<JsonValue, HostError> {
    ctx.require_cap("auth::step_up")?;
    let max_age = match payload.get("max_age_secs") {
        None | Some(JsonValue::Null) => RECENT_MFA_SECS,
        Some(value) => value
            .as_i64()
            .filter(|seconds| (1..=MAX_AGE_SECS).contains(seconds))
            .ok_or_else(|| HostError::InvalidPayload(format!("`max_age_secs` is 1 to {MAX_AGE_SECS}")))?,
    };
    ctx.require_recent_mfa(max_age)?;
    Ok(json!({ "ok": true }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::nexus_store::unix_now;
    use crate::kernel::host::context::STEP_UP_WANTED;
    use crate::kernel::host::test_support::dummy_ctx;

    fn given(ago: i64) -> PluginHostContext {
        dummy_ctx(&["auth::step_up"]).with_factor(Some(unix_now() as i64 - ago), true)
    }

    #[test]
    fn a_recent_factor_passes_and_an_old_one_is_refused_and_noted() {
        assert!(require_recent_mfa(&given(10), &json!({})).is_ok());
        let old = given(RECENT_MFA_SECS + 10);
        assert!(matches!(require_recent_mfa(&old, &json!({})), Err(HostError::StepUp { enrolled: true })));
        assert_eq!(old.rule_cache.get(STEP_UP_WANTED), Some(json!(true)));
        assert!(require_recent_mfa(&old, &json!({ "max_age_secs": 3600 })).is_ok());
    }

    #[test]
    fn no_session_is_refused_but_the_kernels_own_commands_let_it_by() {
        let job = dummy_ctx(&["auth::step_up"]);
        assert!(matches!(require_recent_mfa(&job, &json!({})), Err(HostError::StepUp { enrolled: false })));
        assert!(job.require_recent_factor().is_ok());
    }

    #[test]
    fn the_age_is_bounded_and_the_capability_is_needed() {
        for bad in [json!(0), json!(3601), json!("60")] {
            let refused = require_recent_mfa(&given(0), &json!({ "max_age_secs": bad }));
            assert!(matches!(refused, Err(HostError::InvalidPayload(_))), "{bad}");
        }
        let without = dummy_ctx(&[]).with_factor(Some(unix_now() as i64), true);
        assert!(matches!(require_recent_mfa(&without, &json!({})), Err(HostError::Capability(_))));
    }
}
