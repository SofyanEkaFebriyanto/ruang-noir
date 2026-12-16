use crate::core::CoreError;
use rusqlite::{params, Connection};
use serde::Deserialize;

#[derive(Debug, PartialEq, Eq)]
pub struct MentionTargets {
    pub is_broadcast: bool,
    pub agents: Vec<String>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(untagged)]
pub enum TargetInput {
    One(String),
    Many(Vec<String>),
}

#[derive(Debug, PartialEq, Eq)]
pub enum ResolvedDelivery {
    OwnerOnly,
    Agents {
        recipients_label: Vec<String>,
        deliver_to: Vec<String>,
    },
}

pub fn active_agent_ids(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT agent_id FROM agents WHERE agent_type = 'agent' AND is_active = 1 ORDER BY agent_id ASC",
    )?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn parse_mentions(body: &str, active_agents: &[String]) -> MentionTargets {
    let bytes = body.as_bytes();
    let mut is_broadcast = false;
    let mut matched = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'@' {
            let valid_prefix = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
            if valid_prefix {
                let start = i + 1;
                let mut end = start;
                while end < bytes.len()
                    && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_' || bytes[end] == b'-')
                {
                    end += 1;
                }
                if end > start {
                    let token = body[start..end].to_ascii_lowercase();
                    if token == "semua" {
                        is_broadcast = true;
                    } else if active_agents.iter().any(|a| a == &token)
                        && !matched.iter().any(|a| a == &token)
                    {
                        matched.push(token);
                    }
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }
    MentionTargets {
        is_broadcast,
        agents: matched,
    }
}

pub fn resolve_owner_message_targets(
    conn: &Connection,
    body: &str,
) -> rusqlite::Result<(Vec<String>, Vec<String>)> {
    let active = active_agent_ids(conn)?;
    let parsed = parse_mentions(body, &active);
    if parsed.is_broadcast {
        return Ok((vec!["semua".into()], active));
    }
    if !parsed.agents.is_empty() {
        return Ok((parsed.agents.clone(), parsed.agents));
    }
    if active.iter().any(|a| a == "noir") {
        return Ok((vec!["noir".into()], vec!["noir".into()]));
    }
    Ok((vec![], vec![]))
}

pub fn resolve_agent_rest_targets(
    conn: &Connection,
    sender: &str,
    body: &str,
) -> rusqlite::Result<(Vec<String>, Vec<String>)> {
    let active = active_agent_ids(conn)?;
    let parsed = parse_mentions(body, &active);
    if parsed.is_broadcast {
        let others: Vec<String> = active.into_iter().filter(|a| a != sender).collect();
        return Ok((vec!["semua".into()], others));
    }
    if !parsed.agents.is_empty() {
        let others: Vec<String> = parsed.agents.into_iter().filter(|a| a != sender).collect();
        if !others.is_empty() {
            return Ok((others.clone(), others));
        }
    }
    Ok((vec!["owner".into()], vec![]))
}

pub fn resolve_agent_kirim_targets(
    conn: &Connection,
    sender: &str,
    ke: TargetInput,
) -> Result<ResolvedDelivery, CoreError> {
    let raw: Vec<String> = match ke {
        TargetInput::One(s) => vec![s],
        TargetInput::Many(v) => v,
    };
    if raw.is_empty() {
        return Err(CoreError::BadRequest("penerima 'ke' tidak boleh kosong".into()));
    }
    let normalized: Vec<String> = raw.into_iter().map(|s| s.trim().to_ascii_lowercase()).collect();
    if normalized.iter().any(|s| s.is_empty()) {
        return Err(CoreError::BadRequest("penerima 'ke' memuat nilai kosong".into()));
    }
    if normalized.len() == 1 && (normalized[0] == "owner" || normalized[0] == "sofyan") {
        return Ok(ResolvedDelivery::OwnerOnly);
    }
    let active = active_agent_ids(conn)?;
    if normalized.iter().any(|s| s == "semua") {
        let deliver_to: Vec<String> = active.into_iter().filter(|a| a != sender).collect();
        return Ok(ResolvedDelivery::Agents {
            recipients_label: vec!["semua".into()],
            deliver_to,
        });
    }
    let mut valid = Vec::new();
    for target in normalized {
        if target == "owner" || target == "sofyan" {
            continue;
        }
        let exists: Option<i64> = conn
            .query_row(
                "SELECT is_active FROM agents WHERE agent_id = ?1 AND agent_type = 'agent'",
                params![target],
                |r| r.get(0),
            )
            .ok();
        match exists {
            Some(1) => {
                if !valid.iter().any(|v| v == &target) {
                    valid.push(target);
                }
            }
            Some(_) => {
                return Err(CoreError::BadRequest(format!("agent '{target}' tidak aktif")));
            }
            None => {
                return Err(CoreError::BadRequest(format!("agent '{target}' tidak dikenal")));
            }
        }
    }
    if valid.is_empty() {
        return Ok(ResolvedDelivery::OwnerOnly);
    }
    Ok(ResolvedDelivery::Agents {
        recipients_label: valid.clone(),
        deliver_to: valid,
    })
}
