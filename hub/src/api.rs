use crate::auth::{
    authenticate, random_hex, require_admin, require_agent, require_owner, require_owner_or_scope,
    Caller, PERMISSION_SCOPES, SCOPE_DECISIONS_APPROVE,
};
use crate::core::{
    ack_messages_for_agent, agent_poll, approve_task_owner, can_access_attachment,
    choose_decision, create_task, list_agents_public, list_audit, list_messages_for_owner,
    list_rooms, list_tasks, now, post_message, reject_task_owner, set_agent_status, CoreError,
    PollMode,
};
use crate::tasks::CreateTaskInput;
use crate::{emit, AppState};
use axum::{
    extract::{Multipart, Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
    Json,
};
use rusqlite::params;
use serde::Deserialize;

pub async fn index_ui() -> Html<&'static str> {
    Html(include_str!("../../app/ui/index.html"))
}

pub async fn health() -> &'static str {
    "ok"
}

fn auth_req(state: &AppState, headers: &HeaderMap) -> Result<Caller, CoreError> {
    let db = state.db.lock().unwrap();
    authenticate(&db, &state.cfg.admin_token, headers).map_err(|code| match code {
        StatusCode::UNAUTHORIZED => CoreError::Unauthorized,
        StatusCode::FORBIDDEN => CoreError::Forbidden("akses ditolak".into()),
        _ => CoreError::Internal("kesalahan autentikasi".into()),
    })
}

fn map_auth_err(code: StatusCode) -> CoreError {
    match code {
        StatusCode::FORBIDDEN => CoreError::Forbidden("akses ditolak".into()),
        StatusCode::UNAUTHORIZED => CoreError::Unauthorized,
        _ => CoreError::Internal("kesalahan autentikasi".into()),
    }
}

#[derive(Deserialize)]
pub struct PostMessage {
    pub body: String,
    #[allow(dead_code)]
    pub author: Option<String>,
    pub reply_to: Option<i64>,
    pub attachment_id: Option<i64>,
    pub room: Option<String>,
}

pub async fn post_message_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<PostMessage>,
) -> Result<Json<crate::core::ChatMessage>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    let msg = {
        let mut db = state.db.lock().unwrap();
        post_message(
            &mut db,
            &caller,
            &input.body,
            input.reply_to,
            input.attachment_id,
            input.room.as_deref(),
        )?
    };
    emit(&state, serde_json::json!({"type": "message.created", "message": msg}));
    Ok(Json(msg))
}

#[derive(Deserialize)]
pub struct ListQuery {
    pub since_id: Option<i64>,
    pub limit: Option<i64>,
    pub room: Option<String>,
}

pub async fn list_messages_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    require_owner(&caller).map_err(map_auth_err)?;
    let db = state.db.lock().unwrap();
    let messages = list_messages_for_owner(
        &db,
        q.since_id.unwrap_or(0),
        q.limit.unwrap_or(100),
        q.room.as_deref(),
    )?;
    Ok(Json(serde_json::json!({"messages": messages})))
}

pub async fn list_rooms_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, CoreError> {
    // Owner dan agent sama-sama boleh melihat daftar topik.
    let _caller = auth_req(&state, &headers)?;
    let db = state.db.lock().unwrap();
    Ok(Json(serde_json::json!({"rooms": list_rooms(&db)?})))
}

#[derive(Deserialize)]
pub struct PostDecision {
    pub question: String,
    pub options: Vec<String>,
    #[allow(dead_code)]
    pub author: Option<String>,
}

pub async fn post_decision_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<PostDecision>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    let author = match &caller {
        Caller::Owner { actor, .. } => actor.clone(),
        Caller::Agent { agent_id } => agent_id.clone(),
    };
    let id = {
        let db = state.db.lock().unwrap();
        db.execute(
            "INSERT INTO decisions(question, options, author, created_at) VALUES(?1, ?2, ?3, ?4)",
            params![input.question, serde_json::to_string(&input.options).unwrap(), author, now()],
        )?;
        db.last_insert_rowid()
    };
    let value = serde_json::json!({
        "type": "decision.created",
        "id": id,
        "question": input.question,
        "options": input.options,
        "author": author,
        "status": "open",
    });
    emit(&state, value.clone());
    Ok(Json(value))
}

#[derive(Deserialize)]
pub struct Choose {
    pub choice: String,
}

/// Resolve keputusan: owner selalu boleh, agent hanya dengan scope
/// decisions:approve exact di hub (mis. token shell NoirOS). Scope lain
/// dan "*" wilayah tugas tidak memberi hak ini.
fn resolve_decision(
    state: &AppState,
    headers: &HeaderMap,
    id: i64,
    choice: &str,
) -> Result<serde_json::Value, CoreError> {
    let caller = auth_req(state, headers)?;
    let actor_kind = match &caller {
        Caller::Owner { .. } => "owner",
        Caller::Agent { .. } => "agent",
    };
    let res = {
        let mut db = state.db.lock().unwrap();
        let actor =
            require_owner_or_scope(&db, &caller, SCOPE_DECISIONS_APPROVE).map_err(map_auth_err)?;
        choose_decision(&mut db, &actor, actor_kind, id, choice)?
    };
    emit(state, res.decision_event.clone());
    if let Some(task) = res.linked_task {
        emit(state, serde_json::json!({"type": "task.updated", "task": task}));
    }
    Ok(res.decision_event)
}

pub async fn choose_decision_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(input): Json<Choose>,
) -> Result<Json<serde_json::Value>, CoreError> {
    Ok(Json(resolve_decision(&state, &headers, id, &input.choice)?))
}

#[derive(Deserialize)]
pub struct Resolve {
    pub choice: String,
    /// Klaim klien, tidak dipercaya buat audit. Actor asli dari token.
    #[allow(dead_code)]
    pub via: Option<String>,
}

/// Bentuk yang dipakai shell NoirOS: choice approve atau reject,
/// dipetakan ke pilihan hub Setujui atau Tolak / Revisi.
pub async fn resolve_decision_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(input): Json<Resolve>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let choice = match input.choice.as_str() {
        "approve" => "Setujui",
        "reject" => "Tolak / Revisi",
        other => {
            return Err(CoreError::BadRequest(format!(
                "pilihan resolve tidak valid: {other}, harus approve atau reject"
            )))
        }
    };
    Ok(Json(resolve_decision(&state, &headers, id, choice)?))
}

#[derive(Deserialize)]
pub struct ListTasksQuery {
    pub status: Option<String>,
    pub assignee: Option<String>,
}

pub async fn list_tasks_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ListTasksQuery>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    let assignee = match &caller {
        Caller::Owner { .. } => q.assignee.as_deref(),
        Caller::Agent { agent_id } => Some(agent_id.as_str()),
    };
    let db = state.db.lock().unwrap();
    let tasks = list_tasks(&db, q.status.as_deref(), assignee)?;
    Ok(Json(serde_json::json!({"tasks": tasks})))
}

pub async fn create_task_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<CreateTaskInput>,
) -> Result<Json<crate::tasks::TaskRecord>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    let actor = match &caller {
        Caller::Owner { actor, .. } => actor.clone(),
        Caller::Agent { agent_id } => agent_id.clone(),
    };
    let task = {
        let mut db = state.db.lock().unwrap();
        create_task(&mut db, &actor, input)?
    };
    emit(&state, serde_json::json!({"type": "task.created", "task": task}));
    Ok(Json(task))
}

#[derive(Deserialize)]
pub struct ApproveReq {
    pub note: Option<String>,
}

pub async fn approve_task_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Option<Json<ApproveReq>>,
) -> Result<Json<crate::tasks::TaskRecord>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    let actor = require_owner(&caller).map_err(map_auth_err)?.to_string();
    let note = body.and_then(|b| b.0.note);
    let (task, resolved_did) = {
        let mut db = state.db.lock().unwrap();
        approve_task_owner(&mut db, &actor, &id, note.as_deref())?
    };
    if let Some(did) = resolved_did {
        emit(
            &state,
            serde_json::json!({
                "type": "decision.resolved",
                "id": did,
                "chosen": "Setujui",
                "chosen_by": actor,
            }),
        );
    }
    emit(&state, serde_json::json!({"type": "task.updated", "task": task}));
    Ok(Json(task))
}

#[derive(Deserialize)]
pub struct RejectReq {
    pub reason: String,
}

pub async fn reject_task_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(input): Json<RejectReq>,
) -> Result<Json<crate::tasks::TaskRecord>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    let actor = require_owner(&caller).map_err(map_auth_err)?.to_string();
    let (task, resolved_did) = {
        let mut db = state.db.lock().unwrap();
        reject_task_owner(&mut db, &actor, &id, &input.reason)?
    };
    if let Some(did) = resolved_did {
        emit(
            &state,
            serde_json::json!({
                "type": "decision.resolved",
                "id": did,
                "chosen": "Tolak / Revisi",
                "chosen_by": actor,
            }),
        );
    }
    emit(&state, serde_json::json!({"type": "task.updated", "task": task}));
    Ok(Json(task))
}

#[derive(Deserialize)]
pub struct AuditQuery {
    pub limit: Option<i64>,
    pub actor: Option<String>,
}

pub async fn list_audit_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<AuditQuery>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    require_owner(&caller).map_err(map_auth_err)?;
    let db = state.db.lock().unwrap();
    let audit = list_audit(&db, q.limit.unwrap_or(50), q.actor.as_deref())?;
    Ok(Json(serde_json::json!({"audit": audit})))
}

#[derive(Deserialize)]
pub struct PollQuery {
    pub agent: Option<String>,
    pub mode: Option<String>,
    pub decision_since_id: Option<i64>,
    pub room: Option<String>,
}

pub async fn agent_poll_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<PollQuery>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    let agent_id = require_agent(&caller).map_err(map_auth_err)?.to_string();
    if let Some(req_agent) = q.agent.as_deref() {
        if !req_agent.eq_ignore_ascii_case(&agent_id) {
            return Err(CoreError::Forbidden(
                "tidak boleh membaca poll milik agent lain".into(),
            ));
        }
    }
    let mode = match q.mode.as_deref() {
        Some("peek") => PollMode::Peek,
        None | Some("consume") => PollMode::Consume,
        Some(other) => return Err(CoreError::BadRequest(format!("mode poll tidak valid: {other}"))),
    };
    let mut db = state.db.lock().unwrap();
    Ok(Json(agent_poll(
        &mut db,
        &agent_id,
        mode,
        q.decision_since_id.unwrap_or(0),
        q.room.as_deref(),
    )?))
}

#[derive(Deserialize)]
pub struct AckReq {
    pub message_ids: Vec<i64>,
}

/// Ack sesudah agent selesai memproses pesan hasil poll mode peek.
/// Tanpa ack pesan tetap 'baru', jadi crash di tengah tidak menghilangkan pesan.
pub async fn agent_ack_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<AckReq>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    let agent_id = require_agent(&caller).map_err(map_auth_err)?.to_string();
    let mut db = state.db.lock().unwrap();
    Ok(Json(ack_messages_for_agent(
        &mut db,
        &agent_id,
        &input.message_ids,
    )?))
}

#[derive(Deserialize)]
pub struct AgentStatusReq {
    pub agent: Option<String>,
    pub state: String,
    pub note: Option<String>,
}

pub async fn agent_status_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<AgentStatusReq>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    let (target, actor) = match &caller {
        Caller::Agent { agent_id } => {
            if let Some(req_agent) = input.agent.as_deref() {
                if !req_agent.eq_ignore_ascii_case(agent_id) {
                    return Err(CoreError::Forbidden(
                        "agent hanya boleh mengubah status miliknya sendiri".into(),
                    ));
                }
            }
            (agent_id.clone(), agent_id.clone())
        }
        Caller::Owner { actor, .. } => (
            input
                .agent
                .clone()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| CoreError::BadRequest("field 'agent' wajib diisi".into()))?,
            actor.clone(),
        ),
    };
    let value = {
        let mut db = state.db.lock().unwrap();
        set_agent_status(&mut db, &actor, &target, &input.state, input.note.as_deref())?
    };
    emit(&state, value.clone());
    Ok(Json(value))
}

pub async fn list_admin_agents_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    require_admin(&caller).map_err(map_auth_err)?;
    let db = state.db.lock().unwrap();
    let agents = list_agents_public(&db, true)?;
    Ok(Json(serde_json::json!({"agents": agents})))
}

pub async fn rotate_agent_token_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(agent_id): Path<String>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    require_admin(&caller).map_err(map_auth_err)?;
    let actor = require_owner(&caller).map_err(map_auth_err)?.to_string();
    let token = format!("rn_{}_{}", agent_id, random_hex(40));
    let hashed = crate::auth::hash_token(&token);
    {
        let db = state.db.lock().unwrap();
        let changed = db.execute(
            "UPDATE agents SET token_hash = ?1 WHERE agent_id = ?2 AND agent_type = 'agent'",
            params![hashed, agent_id],
        )?;
        if changed == 0 {
            return Err(CoreError::NotFound(format!("agent '{agent_id}' tidak ditemukan")));
        }
        crate::core::write_audit(
            &db,
            &actor,
            "agent.token_rotated",
            "agent",
            &agent_id,
            serde_json::json!({}),
        )?;
    }
    crate::mcp::invalidate_agent_sessions(&state.mcp_sessions, &agent_id);
    Ok(Json(serde_json::json!({"agent_id": agent_id, "token": token})))
}

#[derive(Deserialize)]
pub struct ActiveReq {
    pub is_active: bool,
}

pub async fn set_agent_active_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(agent_id): Path<String>,
    Json(input): Json<ActiveReq>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    require_admin(&caller).map_err(map_auth_err)?;
    let actor = require_owner(&caller).map_err(map_auth_err)?.to_string();
    {
        let db = state.db.lock().unwrap();
        let changed = db.execute(
            "UPDATE agents SET is_active = ?1 WHERE agent_id = ?2 AND agent_type = 'agent'",
            params![if input.is_active { 1 } else { 0 }, agent_id],
        )?;
        if changed == 0 {
            return Err(CoreError::NotFound(format!("agent '{agent_id}' tidak ditemukan")));
        }
        crate::core::write_audit(
            &db,
            &actor,
            "agent.active_changed",
            "agent",
            &agent_id,
            serde_json::json!({"is_active": input.is_active}),
        )?;
    }
    if !input.is_active {
        crate::mcp::invalidate_agent_sessions(&state.mcp_sessions, &agent_id);
    }
    Ok(Json(serde_json::json!({"agent_id": agent_id, "is_active": input.is_active})))
}

#[derive(Deserialize)]
pub struct ScopesReq {
    pub scopes: Vec<String>,
}

/// Atur scope izin agent, admin saja. Daftar yang dikirim menggantikan
/// scope izin lama (jadi bisa mencabut), wilayah tugas yang sudah ada
/// dipertahankan. Scope di luar daftar izin yang dikenal ditolak,
/// termasuk "admin" dan "*".
pub async fn set_agent_scopes_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(agent_id): Path<String>,
    Json(input): Json<ScopesReq>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    require_admin(&caller).map_err(map_auth_err)?;
    let actor = require_owner(&caller).map_err(map_auth_err)?.to_string();
    let mut wanted: Vec<String> = Vec::new();
    for s in &input.scopes {
        let norm = s.trim().to_ascii_lowercase();
        if !PERMISSION_SCOPES.contains(&norm.as_str()) {
            return Err(CoreError::BadRequest(format!(
                "scope izin tidak dikenal: {s}"
            )));
        }
        if !wanted.contains(&norm) {
            wanted.push(norm);
        }
    }
    let scopes = {
        let db = state.db.lock().unwrap();
        let current: Option<String> = db
            .query_row(
                "SELECT scopes FROM agents WHERE agent_id = ?1 AND agent_type = 'agent'",
                params![agent_id],
                |r| r.get(0),
            )
            .map_err(|_| CoreError::NotFound(format!("agent '{agent_id}' tidak ditemukan")))?;
        let current: Vec<String> =
            serde_json::from_str(&current.unwrap_or_default()).unwrap_or_default();
        let mut merged: Vec<String> = current
            .into_iter()
            .filter(|s| !PERMISSION_SCOPES.iter().any(|p| s.eq_ignore_ascii_case(p)))
            .collect();
        merged.extend(wanted.iter().cloned());
        db.execute(
            "UPDATE agents SET scopes = ?1 WHERE agent_id = ?2 AND agent_type = 'agent'",
            params![serde_json::to_string(&merged).unwrap(), agent_id],
        )?;
        crate::core::write_audit(
            &db,
            &actor,
            "agent.scopes_changed",
            "agent",
            &agent_id,
            serde_json::json!({"permission_scopes": wanted}),
        )?;
        merged
    };
    Ok(Json(
        serde_json::json!({"agent_id": agent_id, "scopes": scopes}),
    ))
}

#[derive(Deserialize)]
pub struct PairingCodeReq {
    pub name: String,
}

pub async fn pairing_code_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<PairingCodeReq>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    require_admin(&caller).map_err(map_auth_err)?;
    let code = random_hex(12);
    let db = state.db.lock().unwrap();
    db.execute(
        "INSERT INTO pairing_codes(code, name, expires_at) VALUES(?1, ?2, ?3)",
        params![code, input.name, now() + 300],
    )?;
    Ok(Json(serde_json::json!({"code": code, "expires_in": 300})))
}

#[derive(Deserialize)]
pub struct RedeemReq {
    pub code: String,
}

pub async fn pairing_redeem_handler(
    State(state): State<AppState>,
    Json(input): Json<RedeemReq>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let db = state.db.lock().unwrap();
    let name: String = db
        .query_row(
            "SELECT name FROM pairing_codes WHERE code = ?1 AND used = 0 AND expires_at > ?2",
            params![input.code, now()],
            |r| r.get(0),
        )
        .map_err(|_| CoreError::Unauthorized)?;
    db.execute("UPDATE pairing_codes SET used = 1 WHERE code = ?1", params![input.code])?;
    let token = random_hex(48);
    db.execute(
        "INSERT INTO clients(name, token_hash, last_seen) VALUES(?1, ?2, ?3)",
        params![name, crate::auth::hash_token(&token), now()],
    )?;
    Ok(Json(serde_json::json!({"token": token, "name": name})))
}

pub async fn upload_attachment_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> Result<Json<serde_json::Value>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    let uploader = match &caller {
        Caller::Owner { actor, .. } => actor.clone(),
        Caller::Agent { agent_id } => agent_id.clone(),
    };
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|_| CoreError::BadRequest("multipart tidak valid".into()))?
    {
        if field.name() != Some("file") {
            continue;
        }
        let raw_name = field.file_name().unwrap_or("file").to_string();
        let filename = raw_name
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("file")
            .chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_'))
            .collect::<String>();
        let filename = if filename.is_empty() { "file".to_string() } else { filename };
        let data = field
            .bytes()
            .await
            .map_err(|_| CoreError::BadRequest("gagal baca lampiran".into()))?;
        if data.len() > state.cfg.max_attachment_bytes {
            return Err(CoreError::PayloadTooLarge("lampiran melebihi batas".into()));
        }
        let hash = crate::supabase::content_hash(&data);
        // Supabase bila terkonfigurasi: path immutable terikat content_hash,
        // kunci hanya di hub. Tanpa env lengkap: penyimpanan lokal lama.
        let (stored_name, backend) = if let Some(cfg) = &state.cfg.supabase {
            let path = crate::supabase::object_path(&hash, &filename);
            crate::supabase::SupabaseStorage::new(cfg.clone())
                .upload(&path, data.to_vec())
                .await
                .map_err(CoreError::Internal)?;
            (format!("supabase:{path}"), "supabase")
        } else {
            let stored_name = format!("{}-{}", random_hex(16), filename);
            std::fs::write(state.cfg.attachments_dir.join(&stored_name), &data)
                .map_err(|e| CoreError::Internal(e.to_string()))?;
            (stored_name, "local")
        };
        let db = state.db.lock().unwrap();
        db.execute(
            "INSERT INTO attachments(filename, stored_name, size, uploaded_by, created_at, content_hash, storage_backend)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![filename, stored_name, data.len() as i64, uploader, now(), hash, backend],
        )?;
        let id = db.last_insert_rowid();
        return Ok(Json(serde_json::json!({"id": id, "filename": filename, "size": data.len(), "content_hash": hash, "storage_backend": backend})));
    }
    Err(CoreError::BadRequest("field file tidak ditemukan".into()))
}

pub async fn download_attachment_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Response, CoreError> {
    let caller = auth_req(&state, &headers)?;
    let stored_name: String = {
        let db = state.db.lock().unwrap();
        if !can_access_attachment(&db, &caller, id)? {
            return Err(CoreError::Forbidden("tidak berhak mengunduh lampiran ini".into()));
        }
        db.query_row(
            "SELECT stored_name FROM attachments WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .map_err(|_| CoreError::NotFound("lampiran tidak ditemukan".into()))?
    };
    let data = if let Some(path) = stored_name.strip_prefix("supabase:") {
        let cfg = state.cfg.supabase.clone().ok_or_else(|| {
            CoreError::Internal("lampiran supabase tapi env supabase tidak terkonfigurasi".into())
        })?;
        crate::supabase::SupabaseStorage::new(cfg)
            .download(path)
            .await
            .map_err(CoreError::Internal)?
    } else {
        std::fs::read(state.cfg.attachments_dir.join(stored_name))
            .map_err(|_| CoreError::NotFound("file lampiran hilang".into()))?
    };
    Ok(([(header::CONTENT_TYPE, "application/octet-stream")], data).into_response())
}

/// Signed URL sesaat (5 menit) untuk lampiran Supabase. Tidak disimpan
/// di mana pun; pemanggil yang berhak saja, sama seperti download.
pub async fn signed_url_attachment_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    let stored_name: String = {
        let db = state.db.lock().unwrap();
        if !can_access_attachment(&db, &caller, id)? {
            return Err(CoreError::Forbidden("tidak berhak mengunduh lampiran ini".into()));
        }
        db.query_row(
            "SELECT stored_name FROM attachments WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .map_err(|_| CoreError::NotFound("lampiran tidak ditemukan".into()))?
    };
    let path = stored_name
        .strip_prefix("supabase:")
        .ok_or_else(|| CoreError::BadRequest("lampiran lokal tidak punya signed url".into()))?;
    let cfg = state.cfg.supabase.clone().ok_or_else(|| {
        CoreError::Internal("lampiran supabase tapi env supabase tidak terkonfigurasi".into())
    })?;
    let url = crate::supabase::SupabaseStorage::new(cfg)
        .signed_url(path, 300)
        .await
        .map_err(CoreError::Internal)?;
    Ok(Json(serde_json::json!({"signed_url": url, "expires_in_secs": 300})))
}
