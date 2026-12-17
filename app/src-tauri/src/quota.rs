//! Tracking kuota dan ranking agent terbaik berdasarkan sisa kuota.
//! Diadaptasi dari `muse-workspace/core/src/quota.rs`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Quota {
    pub plan_label: Option<String>,
    pub plan_used_percent: Option<u8>,
    pub extra_used_percent: Option<u8>,
    pub reset_text: Option<String>,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AgentQuota {
    pub agent: String,
    pub logged_in: Option<bool>,
    pub quota: Option<Quota>,
}

/// Pembacaan gagal (`None`) tidak menghapus nilai lama.
pub fn merge(old: Option<Quota>, fresh: Option<Quota>) -> Option<Quota> {
    fresh.or(old)
}

/// `(tingkat, persen terpakai)` — makin kecil makin baik. `None` berarti habis.
fn rank(item: &AgentQuota) -> Option<(u8, u8)> {
    let Some(q) = &item.quota else {
        return Some((2, 0));
    };
    match (q.plan_used_percent, q.extra_used_percent) {
        (Some(plan), _) if plan < 100 => Some((0, plan)),
        (Some(_), Some(extra)) if extra < 100 => Some((1, extra)),
        (Some(_), _) => None,
        (None, _) => Some((2, 0)),
    }
}

/// Pilih agent yang sudah login dengan sisa kuota paling longgar selain `exclude`.
pub fn best<'a>(agents: &'a [AgentQuota], exclude: &str) -> Option<&'a AgentQuota> {
    agents
        .iter()
        .filter(|a| a.agent != exclude && a.logged_in == Some(true))
        .filter_map(|a| Some((rank(a)?, a)))
        .min_by_key(|(r, _)| *r)
        .map(|(_, a)| a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aq(agent: &str, plan: Option<u8>, extra: Option<u8>) -> AgentQuota {
        AgentQuota {
            agent: agent.into(),
            logged_in: Some(true),
            quota: Some(Quota {
                plan_used_percent: plan,
                extra_used_percent: extra,
                ..Default::default()
            }),
        }
    }

    #[test]
    fn failed_refresh_preserves_old_quota() {
        let old = Quota {
            plan_used_percent: Some(35),
            updated_at_ms: 100,
            ..Default::default()
        };
        assert_eq!(merge(Some(old.clone()), None), Some(old));
    }

    #[test]
    fn best_prefers_plan_before_extra_and_skips_depleted() {
        let list = [
            aq("rakit", Some(100), Some(10)),
            aq("kulik", Some(45), None),
            aq("noir", Some(100), Some(100)),
        ];
        assert_eq!(best(&list, "").map(|a| a.agent.as_str()), Some("kulik"));
        assert_eq!(best(&list, "kulik").map(|a| a.agent.as_str()), Some("rakit"));
    }
}
