use crate::auth::Caller;
use crate::db::with_immediate_tx;
use crate::routing::{
    resolve_agent_kirim_targets, resolve_agent_rest_targets, resolve_owner_message_targets,
    ResolvedDelivery, TargetInput,
};
use crate::tasks::{
    parse_status, scope_allowed, validate_agent_transition, CreateTaskInput, TaskRecord,
    TaskStatus,
};
use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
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
    pub attachment_filename: Option<String>,
    pub attachment_size: Option<i64>,
    pub attachment_mime: Option<String>,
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

/// Mime diturunkan dari ekstensi filename lampiran. Tabel attachments
/// tidak menyimpan mime, jadi ini sumber tunggalnya untuk UI preview.
pub fn mime_from_filename(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        "pdf" => "application/pdf",
        "txt" | "md" | "log" => "text/plain",
        "json" => "application/json",
        "zip" => "application/zip",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        _ => "application/octet-stream",
    }
}

pub fn row_message(row: &rusqlite::Row) -> rusqlite::Result<ChatMessage> {
    let rec_str: String = row.get(6)?;
    let recipients: Vec<String> = serde_json::from_str(&rec_str).unwrap_or_default();
    let attachment_filename: Option<String> = row.get(8)?;
    let attachment_mime = attachment_filename
        .as_deref()
        .map(|n| mime_from_filename(n).to_string());
    Ok(ChatMessage {
        id: row.get(0)?,
        room: row.get(1)?,
        author: row.get(2)?,
        body: row.get(3)?,
        reply_to: row.get(4)?,
        attachment_id: row.get(5)?,
        attachment_filename,
        attachment_size: row.get(9)?,
        attachment_mime,
        recipients,
        created_at: row.get(7)?,
    })
}

/// Kolom pesan plus metadata lampiran, urutan cocok dengan row_message.
const MESSAGE_COLS: &str = "m.id, m.room, m.author, m.body, m.reply_to, m.attachment_id,     m.recipients, m.created_at, a.filename, a.size";

fn fetch_message_by_id(conn: &Connection, id: i64) -> Result<ChatMessage, CoreError> {
    conn.query_row(
        &format!(
            "SELECT {MESSAGE_COLS} FROM messages m
             LEFT JOIN attachments a ON a.id = m.attachment_id WHERE m.id = ?1"
        ),
        params![id],
        row_message,
    )
    .map_err(CoreError::from)
}

/// Normalisasi nama room/topik: slug huruf kecil, angka, dan tanda hubung.
/// Kosong berarti room bawaan 'tim'. Room dibuat implisit oleh pesan pertama.
pub fn normalize_room(room: Option<&str>) -> Result<String, CoreError> {
    let raw = room.unwrap_or("").trim().to_ascii_lowercase();
    if raw.is_empty() {
        return Ok("tim".to_string());
    }
    let valid = raw.len() <= 40
        && !raw.starts_with('-')
        && !raw.ends_with('-')
        && raw
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !valid {
        return Err(CoreError::BadRequest(format!(
            "room tidak valid: '{raw}' (pakai huruf kecil, angka, tanda hubung, maks 40)"
        )));
    }
    Ok(raw)
}

fn insert_message_with_deliveries(
    conn: &Connection,
    room: &str,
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
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![room, author, body, reply_to, attachment_id, rec_json, ts],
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
    room: Option<&str>,
) -> Result<ChatMessage, CoreError> {
    if body.trim().is_empty() && attachment_id.is_none() {
        return Err(CoreError::BadRequest("isi pesan tidak boleh kosong".into()));
    }
    let room = normalize_room(room)?;
    with_immediate_tx(conn, |tx| match caller {
        Caller::Owner { actor, .. } => {
            let (label, deliver) = resolve_owner_message_targets(tx, body)?;
            insert_message_with_deliveries(tx, &room, actor, body, reply_to, attachment_id, &label, &deliver)
        }
        Caller::Agent { agent_id } => {
            if let Some(aid) = attachment_id {
                let uploaded_by: Option<String> = tx
                    .query_row(
                        "SELECT uploaded_by FROM attachments WHERE id = ?1",
                        params![aid],
                        |r| r.get(0),
                    )
                    .optional()?;
                let Some(uploader) = uploaded_by else {
                    return Err(CoreError::NotFound("lampiran tidak ditemukan".into()));
                };
                if uploader != *agent_id {
                    return Err(CoreError::Forbidden("lampiran milik agent lain".into()));
                }
            }
            let (label, deliver) = resolve_agent_rest_targets(tx, agent_id, body)?;
            insert_message_with_deliveries(tx, &room, agent_id, body, reply_to, attachment_id, &label, &deliver)
        }
    })
}

pub fn send_agent_message(
    conn: &mut Connection,
    sender: &str,
    ke: TargetInput,
    isi: &str,
    reply_to: Option<i64>,
    room: Option<&str>,
) -> Result<ChatMessage, CoreError> {
    if isi.trim().is_empty() {
        return Err(CoreError::BadRequest("isi pesan tidak boleh kosong".into()));
    }
    let room = normalize_room(room)?;
    with_immediate_tx(conn, |tx| {
        let delivery = resolve_agent_kirim_targets(tx, sender, ke)?;
        match delivery {
            ResolvedDelivery::OwnerOnly => {
                let label = vec!["owner".to_string()];
                insert_message_with_deliveries(tx, &room, sender, isi, reply_to, None, &label, &[])
            }
            ResolvedDelivery::Agents {
                recipients_label,
                deliver_to,
            } => insert_message_with_deliveries(
                tx,
                &room,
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
    room: Option<&str>,
) -> Result<Vec<ChatMessage>, CoreError> {
    let room_filter = match room {
        Some(r) => Some(normalize_room(Some(r))?),
        None => None,
    };
    let mut stmt = conn.prepare(
        &format!(
            "SELECT {MESSAGE_COLS}
         FROM messages m
         LEFT JOIN attachments a ON a.id = m.attachment_id
         JOIN message_recipients mr ON mr.message_id = m.id
         WHERE mr.agent_id = ?1 AND mr.status = 'baru'
           AND (?2 IS NULL OR m.room = ?2)
         ORDER BY m.id ASC
         LIMIT 100"
        ),
    )?;
    let rows = stmt.query_map(params![agent_id, room_filter], row_message)?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn consume_new_messages_for_agent(
    conn: &mut Connection,
    agent_id: &str,
    room: Option<&str>,
) -> Result<Vec<ChatMessage>, CoreError> {
    with_immediate_tx(conn, |tx| {
        let msgs = peek_new_messages_for_agent(tx, agent_id, room)?;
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

/// Ack eksplisit sesudah agent selesai memproses pesan hasil peek.
/// Hanya baris penerima milik agent ini yang berubah; id asing atau yang
/// sudah dibaca diabaikan, jadi ack aman diulang (idempoten). Inilah yang
/// membuat crash di tengah proses tidak menghilangkan pesan: tanpa ack,
/// pesan tetap 'baru' dan muncul lagi di poll berikutnya.
pub fn ack_messages_for_agent(
    conn: &mut Connection,
    agent_id: &str,
    message_ids: &[i64],
) -> Result<serde_json::Value, CoreError> {
    if message_ids.len() > 500 {
        return Err(CoreError::BadRequest(
            "message_ids maksimal 500 per ack".into(),
        ));
    }
    with_immediate_tx(conn, |tx| {
        let ts = now();
        let mut acked: Vec<i64> = Vec::new();
        for id in message_ids {
            let changed = tx.execute(
                "UPDATE message_recipients
                 SET status = 'dibaca', read_at = ?1
                 WHERE message_id = ?2 AND agent_id = ?3 AND status = 'baru'",
                params![ts, id, agent_id],
            )?;
            if changed > 0 {
                acked.push(*id);
            }
        }
        if !acked.is_empty() {
            write_audit(
                tx,
                agent_id,
                "messages.acked",
                "agent",
                agent_id,
                serde_json::json!({"count": acked.len(), "message_ids": acked}),
            )?;
        }
        Ok(serde_json::json!({
            "agent_id": agent_id,
            "acked": acked.len(),
            "message_ids": acked,
        }))
    })
}

pub fn list_messages_for_owner(
    conn: &Connection,
    since_id: i64,
    limit: i64,
    room: Option<&str>,
) -> Result<Vec<ChatMessage>, CoreError> {
    let room_filter = match room {
        Some(r) => Some(normalize_room(Some(r))?),
        None => None,
    };
    let mut stmt = conn.prepare(
        &format!(
            "SELECT {MESSAGE_COLS} FROM messages m
         LEFT JOIN attachments a ON a.id = m.attachment_id
         WHERE m.id > ?1 AND (?3 IS NULL OR m.room = ?3)
         ORDER BY m.id ASC LIMIT ?2"
        ),
    )?;
    let rows = stmt.query_map(params![since_id, limit, room_filter], row_message)?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

/// Daftar room/topik yang sudah punya pesan, plus 'tim' selalu ada.
pub fn list_rooms(conn: &Connection) -> Result<Vec<serde_json::Value>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT room, COUNT(*), MAX(id) FROM messages GROUP BY room ORDER BY MAX(id) DESC",
    )?;
    let mut rooms: Vec<serde_json::Value> = stmt
        .query_map([], |row| {
            Ok(serde_json::json!({
                "room": row.get::<_, String>(0)?,
                "message_count": row.get::<_, i64>(1)?,
                "last_message_id": row.get::<_, i64>(2)?,
            }))
        })?
        .filter_map(|r| r.ok())
        .collect();
    if !rooms.iter().any(|r| r["room"] == "tim") {
        rooms.push(serde_json::json!({
            "room": "tim", "message_count": 0, "last_message_id": 0,
        }));
    }
    Ok(rooms)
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

pub struct TaskTransitionResult {
    pub task: TaskRecord,
    pub linked_decision: Option<serde_json::Value>,
}

pub struct DecisionChoiceResult {
    pub decision_event: serde_json::Value,
    pub linked_task: Option<TaskRecord>,
}

fn row_task(row: &rusqlite::Row) -> rusqlite::Result<TaskRecord> {
    let history_raw: String = row.get(11)?;
    let history: serde_json::Value =
        serde_json::from_str(&history_raw).unwrap_or_else(|_| serde_json::json!([]));
    Ok(TaskRecord {
        id: row.get(0)?,
        code: row.get(1)?,
        title: row.get(2)?,
        detail: row.get(3)?,
        created_by: row.get(4)?,
        assignee: row.get(5)?,
        scope: row.get(6)?,
        status: row.get(7)?,
        deadline: row.get(8)?,
        result_url: row.get(9)?,
        reason: row.get(10)?,
        history,
        approval_decision_id: row.get(12)?,
        created_at: row.get(13)?,
        updated_at: row.get(14)?,
    })
}

fn fetch_task_by_ref(conn: &Connection, id_or_code: &str) -> Result<TaskRecord, CoreError> {
    let trimmed = id_or_code.trim();
    let res = if let Ok(num) = trimmed.parse::<i64>() {
        conn.query_row(
            "SELECT id, code, title, detail, created_by, assignee, scope, status,
                    deadline, result_url, reason, history, approval_decision_id, created_at, updated_at
             FROM tasks WHERE id = ?1 OR LOWER(code) = LOWER(?2)",
            params![num, trimmed],
            row_task,
        )
        .optional()?
    } else {
        conn.query_row(
            "SELECT id, code, title, detail, created_by, assignee, scope, status,
                    deadline, result_url, reason, history, approval_decision_id, created_at, updated_at
             FROM tasks WHERE LOWER(code) = LOWER(?1)",
            params![trimmed],
            row_task,
        )
        .optional()?
    };
    res.ok_or_else(|| CoreError::NotFound(format!("tugas '{trimmed}' tidak ditemukan")))
}

fn append_history(
    existing: &serde_json::Value,
    from: &str,
    to: &str,
    by: &str,
    note: Option<&str>,
) -> String {
    let mut arr = existing.as_array().cloned().unwrap_or_default();
    arr.push(serde_json::json!({
        "from": from,
        "to": to,
        "by": by,
        "at": now(),
        "note": note,
    }));
    serde_json::Value::Array(arr).to_string()
}

pub fn create_task(
    conn: &mut Connection,
    actor: &str,
    input: CreateTaskInput,
) -> Result<TaskRecord, CoreError> {
    if input.judul.trim().is_empty() || input.detail.trim().is_empty() {
        return Err(CoreError::BadRequest("judul dan detail tugas wajib diisi".into()));
    }
    let assignee = input.untuk.trim().to_ascii_lowercase();
    let scope = input.wilayah.trim().to_ascii_lowercase();
    // Transaksi manual: audit penolakan scope wajib ter-commit sebelum
    // penolakan dikembalikan, agar tidak ikut ter-rollback.
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let agent_row: Option<(String, String, i64)> = tx
        .query_row(
            "SELECT scopes, task_prefix, is_active FROM agents WHERE agent_id = ?1 AND agent_type = 'agent'",
            params![assignee],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((scopes_json, prefix, is_active)) = agent_row else {
        return Err(CoreError::NotFound(format!("agent '{assignee}' tidak ditemukan")));
    };
    if is_active != 1 {
        return Err(CoreError::BadRequest(format!(
            "agent '{assignee}' sedang nonaktif"
        )));
    }
    if !scope_allowed(&scopes_json, &scope) {
        write_audit(
            &tx,
            actor,
            "task.scope_rejected",
            "agent",
            &assignee,
            serde_json::json!({"wilayah": scope, "judul": input.judul}),
        )?;
        tx.commit()?;
        return Err(CoreError::Forbidden(format!(
            "wilayah '{scope}' di luar scope agent '{assignee}'"
        )));
    }
    let like_pattern = format!("{prefix}-%");
    let next_num: i64 = tx.query_row(
        "SELECT COALESCE(MAX(CAST(SUBSTR(code, LENGTH(?1) + 2) AS INTEGER)), 0) + 1
         FROM tasks WHERE code LIKE ?2",
        params![prefix, like_pattern],
        |r| r.get(0),
    )?;
    let code = format!("{prefix}-{next_num:03}");
    let ts = now();
    let history = serde_json::json!([{
        "from": null,
        "to": "baru",
        "by": actor,
        "at": ts,
        "note": null
    }])
    .to_string();
    tx.execute(
        "INSERT INTO tasks(code, title, detail, created_by, assignee, scope, status, deadline, history, created_at, updated_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, 'baru', ?7, ?8, ?9, ?10)",
        params![
            code,
            input.judul,
            input.detail,
            actor,
            assignee,
            scope,
            input.deadline,
            history,
            ts,
            ts
        ],
    )?;
    let id = tx.last_insert_rowid();
    write_audit(
        &tx,
        actor,
        "task.created",
        "task",
        &code,
        serde_json::json!({"assignee": assignee, "scope": scope}),
    )?;
    let task = fetch_task_by_ref(&tx, &id.to_string())?;
    tx.commit()?;
    Ok(task)
}

pub fn claim_task(
    conn: &mut Connection,
    agent_id: &str,
    id_or_code: &str,
) -> Result<TaskRecord, CoreError> {
    with_immediate_tx(conn, |tx| {
        let task = fetch_task_by_ref(tx, id_or_code)?;
        if task.assignee != agent_id {
            return Err(CoreError::Forbidden("tugas ini bukan untuk agent ini".into()));
        }
        if task.status != "baru" {
            return Err(CoreError::Conflict(
                "tugas sudah diambil atau status bukan baru".into(),
            ));
        }
        let ts = now();
        let history = append_history(&task.history, "baru", "diambil", agent_id, None);
        let changed = tx.execute(
            "UPDATE tasks SET status = 'diambil', history = ?1, updated_at = ?2
             WHERE id = ?3 AND assignee = ?4 AND status = 'baru'",
            params![history, ts, task.id, agent_id],
        )?;
        if changed == 0 {
            return Err(CoreError::Conflict(
                "tugas gagal diambil karena sudah berubah".into(),
            ));
        }
        write_audit(
            tx,
            agent_id,
            "task.claimed",
            "task",
            &task.code,
            serde_json::json!({}),
        )?;
        fetch_task_by_ref(tx, &task.code)
    })
}

pub fn update_task_agent(
    conn: &mut Connection,
    agent_id: &str,
    id_or_code: &str,
    status: &str,
    hasil: Option<&str>,
    alasan: Option<&str>,
) -> Result<TaskTransitionResult, CoreError> {
    let to = parse_status(status)?;
    with_immediate_tx(conn, |tx| {
        let task = fetch_task_by_ref(tx, id_or_code)?;
        if task.assignee != agent_id {
            return Err(CoreError::Forbidden("tugas ini bukan milik agent ini".into()));
        }
        let from = parse_status(&task.status)?;
        validate_agent_transition(from, to, alasan)?;
        let ts = now();
        let note = alasan.or(hasil);
        let history = append_history(&task.history, from.as_str(), to.as_str(), agent_id, note);
        let new_result = hasil.map(|s| s.to_string()).or_else(|| task.result_url.clone());
        let new_reason = alasan.map(|s| s.to_string()).or_else(|| task.reason.clone());
        tx.execute(
            "UPDATE tasks SET status = ?1, result_url = ?2, reason = ?3, history = ?4, updated_at = ?5
             WHERE id = ?6",
            params![to.as_str(), new_result, new_reason, history, ts, task.id],
        )?;
        let mut linked_decision = None;
        if to == TaskStatus::MenungguPersetujuan && task.approval_decision_id.is_none() {
            let question = format!("[Tugas {}] {} — setujui hasil?", task.code, task.title);
            let options = serde_json::json!(["Setujui", "Tolak / Revisi"]);
            tx.execute(
                "INSERT INTO decisions(question, options, author, task_id, created_at)
                 VALUES(?1, ?2, ?3, ?4, ?5)",
                params![question, options.to_string(), agent_id, task.id, ts],
            )?;
            let did = tx.last_insert_rowid();
            tx.execute(
                "UPDATE tasks SET approval_decision_id = ?1 WHERE id = ?2",
                params![did, task.id],
            )?;
            linked_decision = Some(serde_json::json!({
                "type": "decision.created",
                "id": did,
                "question": question,
                "options": options,
                "author": agent_id,
                "status": "open",
                "task_id": task.id,
            }));
        }
        write_audit(
            tx,
            agent_id,
            "task.updated",
            "task",
            &task.code,
            serde_json::json!({"from": from.as_str(), "to": to.as_str(), "hasil": hasil, "alasan": alasan}),
        )?;
        Ok(TaskTransitionResult {
            task: fetch_task_by_ref(tx, &task.code)?,
            linked_decision,
        })
    })
}

fn finalize_task_owner(
    tx: &Connection,
    actor: &str,
    id_or_code: &str,
    to: TaskStatus,
    note_or_reason: Option<&str>,
    close_linked_decision: bool,
) -> Result<(TaskRecord, Option<i64>), CoreError> {
    let task = fetch_task_by_ref(tx, id_or_code)?;
    if task.status != "menunggu_persetujuan" {
        return Err(CoreError::Conflict(format!(
            "tugas berstatus '{}', harus 'menunggu_persetujuan'",
            task.status
        )));
    }
    let ts = now();
    let history = append_history(
        &task.history,
        "menunggu_persetujuan",
        to.as_str(),
        actor,
        note_or_reason,
    );
    let reason = if to == TaskStatus::Ditolak {
        note_or_reason.map(|s| s.to_string())
    } else {
        task.reason.clone()
    };
    tx.execute(
        "UPDATE tasks SET status = ?1, reason = ?2, history = ?3, updated_at = ?4 WHERE id = ?5",
        params![to.as_str(), reason, history, ts, task.id],
    )?;
    let mut resolved_decision_id = None;
    if close_linked_decision {
        if let Some(did) = task.approval_decision_id {
            let chosen_label = if to == TaskStatus::Selesai {
                "Setujui"
            } else {
                "Tolak / Revisi"
            };
            let ch = tx.execute(
                "UPDATE decisions SET chosen = ?1, chosen_by = ?2, chosen_at = ?3, status = 'resolved'
                 WHERE id = ?4 AND status = 'open'",
                params![chosen_label, actor, ts, did],
            )?;
            if ch > 0 {
                resolved_decision_id = Some(did);
            }
        }
    }
    write_audit(
        tx,
        actor,
        if to == TaskStatus::Selesai {
            "task.approved"
        } else {
            "task.rejected"
        },
        "task",
        &task.code,
        serde_json::json!({"note": note_or_reason}),
    )?;
    Ok((fetch_task_by_ref(tx, &task.code)?, resolved_decision_id))
}

pub fn approve_task_owner(
    conn: &mut Connection,
    actor: &str,
    id_or_code: &str,
    note: Option<&str>,
) -> Result<(TaskRecord, Option<i64>), CoreError> {
    with_immediate_tx(conn, |tx| {
        finalize_task_owner(tx, actor, id_or_code, TaskStatus::Selesai, note, true)
    })
}

pub fn reject_task_owner(
    conn: &mut Connection,
    actor: &str,
    id_or_code: &str,
    reason: &str,
) -> Result<(TaskRecord, Option<i64>), CoreError> {
    if reason.trim().is_empty() {
        return Err(CoreError::BadRequest("alasan penolakan wajib diisi".into()));
    }
    with_immediate_tx(conn, |tx| {
        finalize_task_owner(tx, actor, id_or_code, TaskStatus::Ditolak, Some(reason), true)
    })
}

/// actor_kind: "owner" atau "agent" (agent berscope decisions:approve,
/// mis. shell NoirOS). chosen_by menyimpan actor apa adanya dan audit
/// menyimpan actor_kind, supaya jelas siapa yang resolve.
pub fn choose_decision(
    conn: &mut Connection,
    actor: &str,
    actor_kind: &str,
    decision_id: i64,
    choice: &str,
) -> Result<DecisionChoiceResult, CoreError> {
    with_immediate_tx(conn, |tx| {
        let ts = now();
        let linked_task_id: Option<i64> = tx
            .query_row(
                "SELECT task_id FROM decisions WHERE id = ?1",
                params![decision_id],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        if linked_task_id.is_some() && choice != "Setujui" && choice != "Tolak / Revisi" {
            return Err(CoreError::BadRequest(format!(
                "pilihan tidak valid untuk keputusan tertaut tugas: {choice}"
            )));
        }
        let changed = tx.execute(
            "UPDATE decisions SET chosen = ?1, chosen_by = ?2, chosen_at = ?3, status = 'resolved'
             WHERE id = ?4 AND status = 'open'",
            params![choice, actor, ts, decision_id],
        )?;
        if changed == 0 {
            return Err(CoreError::Conflict(
                "keputusan sudah dipilih atau tidak ditemukan".into(),
            ));
        }
        let mut linked_task = None;
        if let Some(tid) = linked_task_id {
            let task = fetch_task_by_ref(tx, &tid.to_string())?;
            if task.status == "menunggu_persetujuan" {
                let (to, note) = if choice == "Setujui" {
                    (TaskStatus::Selesai, Some("Disetujui via keputusan hub"))
                } else {
                    (TaskStatus::Ditolak, Some("Ditolak via keputusan hub"))
                };
                let (updated, _) =
                    finalize_task_owner(tx, actor, &tid.to_string(), to, note, false)?;
                linked_task = Some(updated);
            }
        }
        write_audit(
            tx,
            actor,
            "decision.resolved",
            "decision",
            &decision_id.to_string(),
            serde_json::json!({"choice": choice, "actor_kind": actor_kind}),
        )?;
        Ok(DecisionChoiceResult {
            decision_event: serde_json::json!({
                "type": "decision.resolved",
                "id": decision_id,
                "chosen": choice,
                "chosen_by": actor,
                "actor_kind": actor_kind,
            }),
            linked_task,
        })
    })
}

pub fn list_tasks(
    conn: &Connection,
    status: Option<&str>,
    assignee: Option<&str>,
) -> Result<Vec<TaskRecord>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT id, code, title, detail, created_by, assignee, scope, status,
                deadline, result_url, reason, history, approval_decision_id, created_at, updated_at
         FROM tasks
         WHERE (?1 IS NULL OR status = ?1)
           AND (?2 IS NULL OR assignee = ?2)
         ORDER BY id DESC LIMIT 100",
    )?;
    let s = status.map(|v| v.trim().to_ascii_lowercase());
    let a = assignee.map(|v| v.trim().to_ascii_lowercase());
    let rows = stmt.query_map(params![s, a], row_task)?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn list_audit(
    conn: &Connection,
    limit: i64,
    actor: Option<&str>,
) -> Result<Vec<serde_json::Value>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT id, actor_id, action, target_type, target_id, detail, created_at
         FROM audit_log
         WHERE (?1 IS NULL OR actor_id = ?1)
         ORDER BY id DESC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![actor, limit.clamp(1, 500)], |row| {
        let d_raw: String = row.get(5)?;
        let detail: serde_json::Value = serde_json::from_str(&d_raw).unwrap_or_default();
        Ok(serde_json::json!({
            "id": row.get::<_, i64>(0)?,
            "actor_id": row.get::<_, String>(1)?,
            "action": row.get::<_, String>(2)?,
            "target_type": row.get::<_, String>(3)?,
            "target_id": row.get::<_, String>(4)?,
            "detail": detail,
            "created_at": row.get::<_, i64>(6)?,
        }))
    })?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PollMode {
    Peek,
    Consume,
}

pub fn agent_poll(
    conn: &mut Connection,
    agent_id: &str,
    mode: PollMode,
    decision_since_id: i64,
    room: Option<&str>,
) -> Result<serde_json::Value, CoreError> {
    let messages = match mode {
        PollMode::Peek => peek_new_messages_for_agent(conn, agent_id, room)?,
        PollMode::Consume => consume_new_messages_for_agent(conn, agent_id, room)?,
    };
    let pending_tasks = list_tasks(conn, Some("baru"), Some(agent_id))?;
    // Decisions dibaca sejak cursor agent, bukan 20 terakhir: yang baru
    // (id > since) selalu ikut, dan yang masih open selalu ikut walau lama,
    // jadi decision open tidak tenggelam. Urut naik agar cursor maju rapi.
    let since = decision_since_id.max(0);
    let mut stmt = conn.prepare(
        "SELECT id, question, options, author, chosen, chosen_by, status, task_id
         FROM decisions
         WHERE status = 'open' OR id > ?1
         ORDER BY id ASC LIMIT 100",
    )?;
    let decisions: Vec<serde_json::Value> = stmt
        .query_map(params![since], |row| {
            Ok(serde_json::json!({
                "id": row.get::<_, i64>(0)?,
                "question": row.get::<_, String>(1)?,
                "options": serde_json::from_str::<serde_json::Value>(&row.get::<_, String>(2)?).unwrap_or_default(),
                "author": row.get::<_, String>(3)?,
                "chosen": row.get::<_, Option<String>>(4)?,
                "chosen_by": row.get::<_, Option<String>>(5)?,
                "status": row.get::<_, String>(6)?,
                "task_id": row.get::<_, Option<i64>>(7)?,
            }))
        })?
        .filter_map(|r| r.ok())
        .collect();
    let next_decision_id = decisions
        .iter()
        .filter_map(|d| d["id"].as_i64())
        .max()
        .unwrap_or(since)
        .max(since);

    let mut t_stmt = conn.prepare(
        "SELECT id, code, title, detail, created_by, assignee, scope, status,
                deadline, result_url, reason, history, approval_decision_id, created_at, updated_at
         FROM tasks
         WHERE (assignee = ?1 OR created_by = ?1)
           AND status IN ('selesai', 'ditolak')
         ORDER BY updated_at DESC LIMIT 20",
    )?;
    let resolved_tasks: Vec<TaskRecord> = t_stmt
        .query_map(params![agent_id], row_task)?
        .filter_map(|r| r.ok())
        .collect();

    Ok(serde_json::json!({
        "messages": messages,
        "pending_tasks": pending_tasks,
        "decisions": decisions,
        "next_decision_id": next_decision_id,
        "resolved_tasks": resolved_tasks,
    }))
}

pub fn set_agent_status(
    conn: &mut Connection,
    actor: &str,
    agent_id: &str,
    state_str: &str,
    note: Option<&str>,
) -> Result<serde_json::Value, CoreError> {
    with_immediate_tx(conn, |tx| {
        tx.execute(
            "INSERT INTO agent_status(agent, state, note, updated_at) VALUES(?1, ?2, ?3, ?4)
             ON CONFLICT(agent) DO UPDATE SET state = ?2, note = ?3, updated_at = ?4",
            params![agent_id, state_str, note, now()],
        )?;
        write_audit(
            tx,
            actor,
            "agent.status",
            "agent",
            agent_id,
            serde_json::json!({"state": state_str, "note": note}),
        )?;
        Ok(serde_json::json!({
            "type": "agent_status.changed",
            "agent": agent_id,
            "state": state_str,
            "note": note,
        }))
    })
}
