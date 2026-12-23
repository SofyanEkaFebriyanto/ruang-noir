use axum::http::{header, HeaderMap, StatusCode};
use rand::Rng;
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Caller {
    Owner { actor: String, is_admin: bool },
    Agent { agent_id: String },
}

pub fn hash_token(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(token.as_bytes());
    format!("{:x}", h.finalize())
}

pub fn random_hex(len: usize) -> String {
    let mut rng = rand::thread_rng();
    (0..len).map(|_| format!("{:x}", rng.gen_range(0..16))).collect()
}

pub fn bearer(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(|s| s.to_string())
}

pub fn authenticate(
    conn: &Connection,
    admin_token: &str,
    headers: &HeaderMap,
) -> Result<Caller, StatusCode> {
    let token = bearer(headers).ok_or(StatusCode::UNAUTHORIZED)?;
    if token == admin_token {
        return Ok(Caller::Owner {
            actor: "sofyan".into(),
            is_admin: true,
        });
    }
    let hashed = hash_token(&token);
    let client_hit: Option<String> = conn
        .query_row(
            "SELECT name FROM clients WHERE token_hash = ?1",
            params![hashed],
            |r| r.get(0),
        )
        .optional()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if client_hit.is_some() {
        return Ok(Caller::Owner {
            actor: "sofyan".into(),
            is_admin: false,
        });
    }
    let agent_id: Option<String> = conn
        .query_row(
            "SELECT agent_id FROM agents
             WHERE token_hash = ?1 AND agent_type = 'agent' AND is_active = 1",
            params![hashed],
            |r| r.get(0),
        )
        .optional()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    match agent_id {
        Some(id) => Ok(Caller::Agent { agent_id: id }),
        None => Err(StatusCode::UNAUTHORIZED),
    }
}

pub fn require_owner(caller: &Caller) -> Result<&str, StatusCode> {
    match caller {
        Caller::Owner { actor, .. } => Ok(actor.as_str()),
        Caller::Agent { .. } => Err(StatusCode::FORBIDDEN),
    }
}

pub fn require_admin(caller: &Caller) -> Result<(), StatusCode> {
    match caller {
        Caller::Owner { is_admin: true, .. } => Ok(()),
        Caller::Owner { is_admin: false, .. } => Err(StatusCode::FORBIDDEN),
        Caller::Agent { .. } => Err(StatusCode::FORBIDDEN),
    }
}

pub fn require_agent(caller: &Caller) -> Result<&str, StatusCode> {
    match caller {
        Caller::Agent { agent_id } => Ok(agent_id.as_str()),
        Caller::Owner { .. } => Err(StatusCode::FORBIDDEN),
    }
}

/// Scope izin yang dikenal hub. Kolom agents.scopes juga memuat wilayah
/// tugas (mis. "coding"), jadi scope izin hanya cocok exact match.
/// "*" wilayah tugas (Noir) sengaja TIDAK memberi scope izin apa pun.
pub const PERMISSION_SCOPES: [&str; 5] = [
    "hub:read",
    "chat:write",
    "tasks:read",
    "tasks:write",
    "decisions:approve",
];

pub const SCOPE_DECISIONS_APPROVE: &str = "decisions:approve";

pub fn agent_has_scope(conn: &Connection, agent_id: &str, scope: &str) -> Result<bool, StatusCode> {
    let scopes_json: Option<String> = conn
        .query_row(
            "SELECT scopes FROM agents
             WHERE agent_id = ?1 AND agent_type = 'agent' AND is_active = 1",
            params![agent_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let Some(scopes_json) = scopes_json else {
        return Ok(false);
    };
    let scopes: Vec<String> = serde_json::from_str(&scopes_json).unwrap_or_default();
    Ok(scopes.iter().any(|s| s.eq_ignore_ascii_case(scope)))
}

/// Owner selalu boleh. Agent hanya boleh bila scopes-nya memuat scope izin
/// itu exact. Mengembalikan actor buat chosen_by dan audit: "sofyan" buat
/// owner, agent_id (mis. "shell") buat agent berscope.
pub fn require_owner_or_scope(
    conn: &Connection,
    caller: &Caller,
    scope: &str,
) -> Result<String, StatusCode> {
    match caller {
        Caller::Owner { actor, .. } => Ok(actor.clone()),
        Caller::Agent { agent_id } => {
            if agent_has_scope(conn, agent_id, scope)? {
                Ok(agent_id.clone())
            } else {
                Err(StatusCode::FORBIDDEN)
            }
        }
    }
}
