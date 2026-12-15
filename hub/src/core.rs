use crate::auth::Caller;
use crate::db::with_immediate_tx;
use crate::routing::{
    resolve_agent_kirim_targets, resolve_agent_rest_targets, resolve_owner_message_targets,
    ResolvedDelivery, TargetInput,
};
use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Debug)]
pub enum CoreError {
    Unauthorized,
    Forbidden(String),
    BadRequest(String),
    NotFound(String),
    Conflict(String),
    PayloadTooLarge(String),
    Internal(String),
}

impl From<rusqlite::Error> for CoreError {
    fn from(err: rusqlite::Error) -> Self {
        CoreError::Internal(err.to_string())
    }
}

impl CoreError {
    pub fn status_code(&self) -> StatusCode {
        match self {
            CoreError::Unauthorized => StatusCode::UNAUTHORIZED,
            CoreError::Forbidden(_) => StatusCode::FORBIDDEN,
            CoreError::BadRequest(_) => StatusCode::BAD_REQUEST,
            CoreError::NotFound(_) => StatusCode::NOT_FOUND,
            CoreError::Conflict(_) => StatusCode::CONFLICT,
            CoreError::PayloadTooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
            CoreError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    pub fn message(&self) -> String {
        match self {
            CoreError::Unauthorized => "unauthorized".into(),
            CoreError::Forbidden(m)
            | CoreError::BadRequest(m)
            | CoreError::NotFound(m)
            | CoreError::Conflict(m)
            | CoreError::PayloadTooLarge(m)
            | CoreError::Internal(m) => m.clone(),
        }
    }
}

impl IntoResponse for CoreError {
    fn into_response(self) -> Response {
        let code = self.status_code();
        let msg = self.message();
        (code, Json(serde_json::json!({"error": msg}))).into_response()
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ChatMessage {
    pub id: i64,
    pub room: String,
    pub author: String,
    pub body: String,
    pub reply_to: Option<i64>,
    pub attachment_id: Option<i64>,
    pub recipients: Vec<String>,
    pub created_at: i64,
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

pub fn write_audit(
    conn: &Connection,
    actor: &str,
    action: &str,
    target_type: &str,
    target_id: &str,
    detail: serde_json::Value,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO audit_log(actor_id, action, target_type, target_id, detail, created_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
        params![actor, action, target_type, target_id, detail.to_string(), now()],
    )?;
    Ok(())
}

pub fn row_message(row: &rusqlite::Row) -> rusqlite::Result<ChatMessage> {
    let rec_str: String = row.get(6)?;
    let recipients: Vec<String> = serde_json::from_str(&rec_str).unwrap_or_default();
    Ok(ChatMessage {
        id: row.get(0)?,
        room: row.get(1)?,
        author: row.get(2)?,
        body: row.get(3)?,
        reply_to: row.get(4)?,
        attachment_id: row.get(5)?,
        recipients,
        created_at: row.get(7)?,
    })
}

fn fetch_message_by_id(conn: &Connection, id: i64) -> Result<ChatMessage, CoreError> {
    conn.query_row(
        "SELECT id, room, author, body, reply_to, attachment_id, recipients, created_at
         FROM messages WHERE id = ?1",
        params![id],
        row_message,
    )
    .map_err(CoreError::from)
}

fn insert_message_with_deliveries(
    conn: &Connection,
    author: &str,
    body: &str,
    reply_to: Option<i64>,
    attachment_id: Option<i64>,
    recipients_label: &[String],
    deliver_to: &[String],
) -> Result<ChatMessage, CoreError> {
    let ts = now();
    let rec_json = serde_json::to_string(recipients_label).unwrap_or_else(|_| "[]".into());
    conn.execute(
        "INSERT INTO messages(room, author, body, reply_to, attachment_id, recipients, created_at)
         VALUES('tim', ?1, ?2, ?3, ?4, ?5, ?6)",
        params![author, body, reply_to, attachment_id, rec_json, ts],
    )?;
    let id = conn.last_insert_rowid();
    for target in deliver_to {
        conn.execute(
            "INSERT OR IGNORE INTO message_recipients(message_id, agent_id, status)
             VALUES(?1, ?2, 'baru')",
            params![id, target],
        )?;
    }
    write_audit(
        conn,
        author,
        "message.sent",
        "message",
        &id.to_string(),
        serde_json::json!({"recipients": recipients_label}),
    )?;
    fetch_message_by_id(conn, id)
}

pub fn post_message(
    conn: &mut Connection,
    caller: &Caller,
    body: &str,
    reply_to: Option<i64>,
    attachment_id: Option<i64>,
) -> Result<ChatMessage, CoreError> {
    if body.trim().is_empty() && attachment_id.is_none() {
        return Err(CoreError::BadRequest("isi pesan tidak boleh kosong".into()));
    }
    with_immediate_tx(conn, |tx| match caller {
        Caller::Owner { actor, .. } => {
            let (label, deliver) = resolve_owner_message_targets(tx, body)?;
            insert_message_with_deliveries(tx, actor, body, reply_to, attachment_id, &label, &deliver)
        }
        Caller::Agent { agent_id } => {
            let (label, deliver) = resolve_agent_rest_targets(tx, agent_id, body)?;
            insert_message_with_deliveries(tx, agent_id, body, reply_to, attachment_id, &label, &deliver)
        }
    })
}

pub fn send_agent_message(
    conn: &mut Connection,
    sender: &str,
    ke: TargetInput,
    isi: &str,
    reply_to: Option<i64>,
) -> Result<ChatMessage, CoreError> {
    if isi.trim().is_empty() {
        return Err(CoreError::BadRequest("isi pesan tidak boleh kosong".into()));
    }
    with_immediate_tx(conn, |tx| {
        let delivery = resolve_agent_kirim_targets(tx, sender, ke)?;
        match delivery {
            ResolvedDelivery::OwnerOnly => {
                let label = vec!["owner".to_string()];
                insert_message_with_deliveries(tx, sender, isi, reply_to, None, &label, &[])
            }
            ResolvedDelivery::Agents {
                recipients_label,
                deliver_to,
            } => insert_message_with_deliveries(
                tx,
                sender,
                isi,
                reply_to,
                None,
                &recipients_label,
                &deliver_to,
            ),
        }
    })
}

pub fn peek_new_messages_for_agent(
    conn: &Connection,
    agent_id: &str,
) -> Result<Vec<ChatMessage>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT m.id, m.room, m.author, m.body, m.reply_to, m.attachment_id, m.recipients, m.created_at
         FROM messages m
         JOIN message_recipients mr ON mr.message_id = m.id
         WHERE mr.agent_id = ?1 AND mr.status = 'baru'
         ORDER BY m.id ASC
         LIMIT 100",
    )?;
    let rows = stmt.query_map(params![agent_id], row_message)?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn consume_new_messages_for_agent(
    conn: &mut Connection,
    agent_id: &str,
) -> Result<Vec<ChatMessage>, CoreError> {
    with_immediate_tx(conn, |tx| {
        let msgs = peek_new_messages_for_agent(tx, agent_id)?;
        if !msgs.is_empty() {
            let ts = now();
            for m in &msgs {
                tx.execute(
                    "UPDATE message_recipients
                     SET status = 'dibaca', read_at = ?1
                     WHERE message_id = ?2 AND agent_id = ?3 AND status = 'baru'",
                    params![ts, m.id, agent_id],
                )?;
            }
            let ids: Vec<i64> = msgs.iter().map(|m| m.id).collect();
            write_audit(
                tx,
                agent_id,
                "messages.consumed",
                "agent",
                agent_id,
                serde_json::json!({"count": msgs.len(), "message_ids": ids}),
            )?;
        }
        Ok(msgs)
    })
}

pub fn list_messages_for_owner(
    conn: &Connection,
    since_id: i64,
    limit: i64,
) -> Result<Vec<ChatMessage>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT id, room, author, body, reply_to, attachment_id, recipients, created_at
         FROM messages WHERE id > ?1 ORDER BY id ASC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![since_id, limit], row_message)?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn can_access_attachment(
    conn: &Connection,
    caller: &Caller,
    attachment_id: i64,
) -> Result<bool, CoreError> {
    match caller {
        Caller::Owner { .. } => Ok(true),
        Caller::Agent { agent_id } => {
            let uploaded_by: Option<String> = conn
                .query_row(
                    "SELECT uploaded_by FROM attachments WHERE id = ?1",
                    params![attachment_id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(uploader) = uploaded_by else {
                return Err(CoreError::NotFound("lampiran tidak ditemukan".into()));
            };
            if uploader == *agent_id {
                return Ok(true);
            }
            let delivered: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM messages m
                     JOIN message_recipients mr ON mr.message_id = m.id
                     WHERE m.attachment_id = ?1 AND mr.agent_id = ?2
                     LIMIT 1",
                    params![attachment_id, agent_id],
                    |r| r.get(0),
                )
                .optional()?;
            Ok(delivered.is_some())
        }
    }
}

pub fn list_agents_public(
    conn: &Connection,
    include_inactive: bool,
) -> Result<Vec<serde_json::Value>, CoreError> {
    let sql = if include_inactive {
        "SELECT agent_id, display_name, role, color, agent_type, scopes, task_prefix, poll_interval_minutes, is_active
         FROM agents ORDER BY agent_id ASC"
    } else {
        "SELECT agent_id, display_name, role, color, agent_type, scopes, task_prefix, poll_interval_minutes, is_active
         FROM agents WHERE is_active = 1 ORDER BY agent_id ASC"
    };
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], |row| {
        let scopes_raw: String = row.get(5)?;
        let scopes: serde_json::Value = serde_json::from_str(&scopes_raw).unwrap_or_default();
        Ok(serde_json::json!({
            "agent_id": row.get::<_, String>(0)?,
            "display_name": row.get::<_, String>(1)?,
            "role": row.get::<_, String>(2)?,
            "color": row.get::<_, String>(3)?,
            "agent_type": row.get::<_, String>(4)?,
            "scopes": scopes,
            "task_prefix": row.get::<_, String>(6)?,
            "poll_interval_minutes": row.get::<_, i64>(7)?,
            "is_active": row.get::<_, i64>(8)? == 1,
        }))
    })?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}
