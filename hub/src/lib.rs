use axum::{
    extract::{ws::{Message, WebSocket, WebSocketUpgrade}, Multipart, Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use futures_util::{SinkExt, StreamExt};
use rusqlite::{params, Connection};
use serde::Deserialize;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tokio::sync::broadcast;

pub mod auth;
pub mod core;
pub mod db;
pub mod routing;
pub mod tasks;

#[derive(Clone)]
pub struct Config {
    pub db_path: PathBuf,
    pub attachments_dir: PathBuf,
    pub admin_token: String,
    pub max_attachment_bytes: usize,
}

#[derive(Clone)]
struct AppState {
    db: Arc<Mutex<Connection>>,
    cfg: Config,
    events: broadcast::Sender<String>,
}

pub fn build_app(cfg: Config) -> Result<Router, Box<dyn std::error::Error>> {
    std::fs::create_dir_all(&cfg.attachments_dir)?;
    let conn = db::open_db(&cfg.db_path)?;
    let (events, _) = broadcast::channel(256);
    let state = AppState { db: Arc::new(Mutex::new(conn)), cfg, events };
    Ok(Router::new()
        .route("/", get(|| async {
            axum::response::Html(include_str!("../../app/ui/index.html"))
        }))
        .route("/health", get(|| async { "ok" }))
        .route("/messages", post(post_message).get(list_messages))
        .route("/decisions", post(post_decision))
        .route("/decisions/{id}/choose", post(choose_decision))
        .route("/tasks", get(list_tasks_handler).post(create_task_handler))
        .route("/tasks/{id}/approve", post(approve_task_handler))
        .route("/tasks/{id}/reject", post(reject_task_handler))
        .route("/audit", get(list_audit_handler))
        .route("/agent/poll", get(agent_poll))
        .route("/agent/status", post(agent_status))
        .route("/pairing/codes", post(pairing_code))
        .route("/pairing/redeem", post(pairing_redeem))
        .route("/admin/agents", get(list_admin_agents))
        .route("/admin/agents/{agent_id}/token", post(rotate_agent_token_handler))
        .route("/admin/agents/{agent_id}/active", post(set_agent_active_handler))
        .route("/attachments", post(upload_attachment))
        .route("/attachments/{id}", get(download_attachment))
        .route("/ws", get(ws_handler))
        .layer(tower_http::cors::CorsLayer::permissive())
        .with_state(state))
}

fn status_to_core(status: StatusCode) -> core::CoreError {
    match status {
        StatusCode::UNAUTHORIZED => core::CoreError::Unauthorized,
        StatusCode::FORBIDDEN => core::CoreError::Forbidden("forbidden".into()),
        StatusCode::NOT_FOUND => core::CoreError::NotFound("tidak ditemukan".into()),
        StatusCode::CONFLICT => core::CoreError::Conflict("konflik".into()),
        StatusCode::PAYLOAD_TOO_LARGE => {
            core::CoreError::PayloadTooLarge("payload terlalu besar".into())
        }
        StatusCode::BAD_REQUEST => core::CoreError::BadRequest("bad request".into()),
        _ => core::CoreError::Internal(status.to_string()),
    }
}

fn authenticate_caller(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<auth::Caller, core::CoreError> {
    let db = state.db.lock().unwrap();
    auth::authenticate(&db, &state.cfg.admin_token, headers).map_err(status_to_core)
}

fn caller_identity(caller: &auth::Caller) -> String {
    match caller {
        auth::Caller::Owner { actor, .. } => actor.clone(),
        auth::Caller::Agent { agent_id } => agent_id.clone(),
    }
}

async fn list_admin_agents(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let db = state.db.lock().unwrap();
    let caller = auth::authenticate(&db, &state.cfg.admin_token, &headers)?;
    auth::require_admin(&caller)?;
    let agents = core::list_agents_public(&db, true).map_err(|e| e.status_code())?;
    Ok(Json(serde_json::json!({"agents": agents})))
}

async fn rotate_agent_token_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(agent_id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let db = state.db.lock().unwrap();
    let caller = auth::authenticate(&db, &state.cfg.admin_token, &headers)?;
    auth::require_admin(&caller)?;
    let actor = auth::require_owner(&caller)?.to_string();
    let token = format!("rn_{agent_id}_{}", auth::random_hex(40));
    let changed = db
        .execute(
            "UPDATE agents SET token_hash = ?1
             WHERE agent_id = ?2 AND agent_type = 'agent'",
            params![auth::hash_token(&token), agent_id],
        )
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if changed == 0 {
        return Err(StatusCode::NOT_FOUND);
    }
    core::write_audit(&db, &actor, "agent.token_rotated", "agent", &agent_id, serde_json::json!({}))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({"agent_id": agent_id, "token": token})))
}

#[derive(Deserialize)]
struct SetActiveRequest {
    is_active: bool,
}

async fn set_agent_active_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(agent_id): Path<String>,
    Json(input): Json<SetActiveRequest>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let db = state.db.lock().unwrap();
    let caller = auth::authenticate(&db, &state.cfg.admin_token, &headers)?;
    auth::require_admin(&caller)?;
    let actor = auth::require_owner(&caller)?.to_string();
    let changed = db
        .execute(
            "UPDATE agents SET is_active = ?1
             WHERE agent_id = ?2 AND agent_type = 'agent'",
            params![if input.is_active { 1 } else { 0 }, agent_id],
        )
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if changed == 0 {
        return Err(StatusCode::NOT_FOUND);
    }
    core::write_audit(
        &db,
        &actor,
        "agent.active_changed",
        "agent",
        &agent_id,
        serde_json::json!({"is_active": input.is_active}),
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({"agent_id": agent_id, "is_active": input.is_active})))
}

fn emit(state: &AppState, value: serde_json::Value) {
    let _ = state.events.send(value.to_string());
}

#[derive(Deserialize)]
struct PostMessage {
    body: String,
    // Diabaikan: author selalu diturunkan dari Caller terautentikasi.
    author: Option<String>,
    reply_to: Option<i64>,
    attachment_id: Option<i64>,
}

async fn post_message(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<PostMessage>,
) -> Result<Json<core::ChatMessage>, core::CoreError> {
    let _ = &input.author;
    let caller = authenticate_caller(&state, &headers)?;
    let msg = {
        let mut db = state.db.lock().unwrap();
        core::post_message(&mut db, &caller, &input.body, input.reply_to, input.attachment_id)?
    };
    emit(&state, serde_json::json!({"type": "message.created", "message": msg}));
    Ok(Json(msg))
}

#[derive(Deserialize)]
struct ListQuery {
    since_id: Option<i64>,
    limit: Option<i64>,
}

async fn list_messages(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> Result<Json<serde_json::Value>, core::CoreError> {
    let caller = authenticate_caller(&state, &headers)?;
    auth::require_owner(&caller).map_err(status_to_core)?;
    let db = state.db.lock().unwrap();
    let messages =
        core::list_messages_for_owner(&db, q.since_id.unwrap_or(0), q.limit.unwrap_or(100))?;
    Ok(Json(serde_json::json!({"messages": messages})))
}

#[derive(Deserialize)]
struct PostDecision {
    question: String,
    options: Vec<String>,
    // Diabaikan: author selalu diturunkan dari Caller terautentikasi.
    author: Option<String>,
}

async fn post_decision(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<PostDecision>,
) -> Result<Json<serde_json::Value>, core::CoreError> {
    let _ = &input.author;
    let caller = authenticate_caller(&state, &headers)?;
    let author = caller_identity(&caller);
    let id = {
        let db = state.db.lock().unwrap();
        db.execute(
            "INSERT INTO decisions(question, options, author, created_at) VALUES(?1, ?2, ?3, ?4)",
            params![input.question, serde_json::to_string(&input.options).unwrap_or_else(|_| "[]".into()), author, core::now()],
        )?;
        db.last_insert_rowid()
    };
    let value = serde_json::json!({
        "type": "decision.created", "id": id, "question": input.question,
        "options": input.options, "author": author, "status": "open"
    });
    emit(&state, value.clone());
    Ok(Json(value))
}

#[derive(Deserialize)]
struct Choose {
    choice: String,
}

async fn choose_decision(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(input): Json<Choose>,
) -> Result<Json<serde_json::Value>, core::CoreError> {
    let caller = authenticate_caller(&state, &headers)?;
    let actor = auth::require_owner(&caller).map_err(status_to_core)?.to_string();
    let res = {
        let mut db = state.db.lock().unwrap();
        core::choose_decision(&mut db, &actor, id, &input.choice)?
    };
    emit(&state, res.decision_event.clone());
    if let Some(task) = res.linked_task {
        emit(&state, serde_json::json!({"type": "task.updated", "task": task}));
    }
    Ok(Json(res.decision_event))
}

#[derive(Deserialize)]
struct ListTasksQuery {
    status: Option<String>,
    assignee: Option<String>,
}

async fn list_tasks_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ListTasksQuery>,
) -> Result<Json<serde_json::Value>, core::CoreError> {
    let caller = authenticate_caller(&state, &headers)?;
    let assignee = match &caller {
        auth::Caller::Owner { .. } => q.assignee.as_deref(),
        auth::Caller::Agent { agent_id } => Some(agent_id.as_str()),
    };
    let db = state.db.lock().unwrap();
    let tasks = core::list_tasks(&db, q.status.as_deref(), assignee)?;
    Ok(Json(serde_json::json!({"tasks": tasks})))
}

async fn create_task_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<crate::tasks::CreateTaskInput>,
) -> Result<Json<crate::tasks::TaskRecord>, core::CoreError> {
    let caller = authenticate_caller(&state, &headers)?;
    let actor = caller_identity(&caller);
    let task = {
        let mut db = state.db.lock().unwrap();
        core::create_task(&mut db, &actor, input)?
    };
    emit(&state, serde_json::json!({"type": "task.created", "task": task}));
    Ok(Json(task))
}

#[derive(Deserialize)]
struct ApproveReq {
    note: Option<String>,
}

async fn approve_task_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Option<Json<ApproveReq>>,
) -> Result<Json<crate::tasks::TaskRecord>, core::CoreError> {
    let caller = authenticate_caller(&state, &headers)?;
    let actor = auth::require_owner(&caller).map_err(status_to_core)?.to_string();
    let note = body.and_then(|b| b.0.note);
    let (task, resolved_did) = {
        let mut db = state.db.lock().unwrap();
        core::approve_task_owner(&mut db, &actor, &id, note.as_deref())?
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
struct RejectReq {
    reason: String,
}

async fn reject_task_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(input): Json<RejectReq>,
) -> Result<Json<crate::tasks::TaskRecord>, core::CoreError> {
    let caller = authenticate_caller(&state, &headers)?;
    let actor = auth::require_owner(&caller).map_err(status_to_core)?.to_string();
    let (task, resolved_did) = {
        let mut db = state.db.lock().unwrap();
        core::reject_task_owner(&mut db, &actor, &id, &input.reason)?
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
struct AuditQuery {
    limit: Option<i64>,
    actor: Option<String>,
}

async fn list_audit_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<AuditQuery>,
) -> Result<Json<serde_json::Value>, core::CoreError> {
    let caller = authenticate_caller(&state, &headers)?;
    auth::require_owner(&caller).map_err(status_to_core)?;
    let db = state.db.lock().unwrap();
    let audit = core::list_audit(&db, q.limit.unwrap_or(50), q.actor.as_deref())?;
    Ok(Json(serde_json::json!({"audit": audit})))
}

#[derive(Deserialize)]
struct PollQuery {
    agent: Option<String>,
    mode: Option<String>,
}

async fn agent_poll(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<PollQuery>,
) -> Result<Json<serde_json::Value>, core::CoreError> {
    let caller = authenticate_caller(&state, &headers)?;
    let me = auth::require_agent(&caller)
        .map_err(status_to_core)?
        .to_string();
    if let Some(agent) = &q.agent {
        if *agent != me {
            return Err(core::CoreError::Forbidden(
                "tidak boleh polling atas nama agent lain".into(),
            ));
        }
    }
    let peek = match q.mode.as_deref() {
        Some("peek") => true,
        Some("consume") | None => false,
        Some(other) => {
            return Err(core::CoreError::BadRequest(format!(
                "mode tidak dikenal: {other}"
            )));
        }
    };
    let mut db = state.db.lock().unwrap();
    let messages = if peek {
        core::peek_new_messages_for_agent(&db, &me)?
    } else {
        core::consume_new_messages_for_agent(&mut db, &me)?
    };
    let decisions: Vec<serde_json::Value> = {
        let mut stmt = db.prepare(
            "SELECT id, question, options, author, chosen, status FROM decisions ORDER BY id DESC LIMIT 20",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(serde_json::json!({
                "id": row.get::<_, i64>(0)?,
                "question": row.get::<_, String>(1)?,
                "options": serde_json::from_str::<serde_json::Value>(&row.get::<_, String>(2)?).unwrap_or_default(),
                "author": row.get::<_, String>(3)?,
                "chosen": row.get::<_, Option<String>>(4)?,
                "status": row.get::<_, String>(5)?,
            }))
        })?;
        rows.filter_map(|r| r.ok()).collect()
    };
    let pending_tasks = core::list_tasks(&db, Some("baru"), Some(me.as_str()))?;
    Ok(Json(serde_json::json!({
        "messages": messages,
        "pending_tasks": pending_tasks,
        "decisions": decisions,
    })))
}

#[derive(Deserialize)]
struct AgentStatus {
    agent: Option<String>,
    state: String,
    note: Option<String>,
}

async fn agent_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<AgentStatus>,
) -> Result<Json<serde_json::Value>, core::CoreError> {
    let caller = authenticate_caller(&state, &headers)?;
    let me = auth::require_agent(&caller)
        .map_err(status_to_core)?
        .to_string();
    if let Some(agent) = &input.agent {
        if *agent != me {
            return Err(core::CoreError::Forbidden(
                "tidak boleh mengubah status agent lain".into(),
            ));
        }
    }
    {
        let db = state.db.lock().unwrap();
        db.execute(
            "INSERT INTO agent_status(agent, state, note, updated_at) VALUES(?1, ?2, ?3, ?4)
             ON CONFLICT(agent) DO UPDATE SET state = ?2, note = ?3, updated_at = ?4",
            params![me, input.state, input.note, core::now()],
        )?;
    }
    let value = serde_json::json!({
        "type": "agent_status.changed", "agent": me,
        "state": input.state, "note": input.note
    });
    emit(&state, value.clone());
    Ok(Json(value))
}

#[derive(Deserialize)]
struct PairingCodeReq {
    name: String,
}

async fn pairing_code(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<PairingCodeReq>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let token = auth::bearer(&headers).ok_or(StatusCode::UNAUTHORIZED)?;
    if token != state.cfg.admin_token {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let code = auth::random_hex(12);
    let db = state.db.lock().unwrap();
    db.execute(
        "INSERT INTO pairing_codes(code, name, expires_at) VALUES(?1, ?2, ?3)",
        params![code, input.name, core::now() + 300],
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({"code": code, "expires_in": 300})))
}

#[derive(Deserialize)]
struct RedeemReq {
    code: String,
}

async fn pairing_redeem(
    State(state): State<AppState>,
    Json(input): Json<RedeemReq>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let db = state.db.lock().unwrap();
    let name: String = db
        .query_row(
            "SELECT name FROM pairing_codes WHERE code = ?1 AND used = 0 AND expires_at > ?2",
            params![input.code, core::now()],
            |r| r.get(0),
        )
        .map_err(|_| StatusCode::UNAUTHORIZED)?;
    db.execute("UPDATE pairing_codes SET used = 1 WHERE code = ?1", params![input.code])
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let token = auth::random_hex(48);
    db.execute(
        "INSERT INTO clients(name, token_hash, last_seen) VALUES(?1, ?2, ?3)",
        params![name, auth::hash_token(&token), core::now()],
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({"token": token, "name": name})))
}

async fn upload_attachment(
    State(state): State<AppState>,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> Result<Json<serde_json::Value>, core::CoreError> {
    let caller = authenticate_caller(&state, &headers)?;
    let uploaded_by = caller_identity(&caller);
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|_| core::CoreError::BadRequest("multipart tidak valid".into()))?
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
            .map_err(|_| core::CoreError::BadRequest("isi file tidak terbaca".into()))?;
        if data.len() > state.cfg.max_attachment_bytes {
            return Err(core::CoreError::PayloadTooLarge(
                "ukuran lampiran melebihi batas".into(),
            ));
        }
        let stored_name = format!("{}-{}", auth::random_hex(16), filename);
        std::fs::write(state.cfg.attachments_dir.join(&stored_name), &data)
            .map_err(|e| core::CoreError::Internal(e.to_string()))?;
        let db = state.db.lock().unwrap();
        db.execute(
            "INSERT INTO attachments(filename, stored_name, size, uploaded_by, created_at) VALUES(?1, ?2, ?3, ?4, ?5)",
            params![filename, stored_name, data.len() as i64, uploaded_by, core::now()],
        )?;
        let id = db.last_insert_rowid();
        return Ok(Json(serde_json::json!({"id": id, "filename": filename, "size": data.len()})));
    }
    Err(core::CoreError::BadRequest("field file tidak ditemukan".into()))
}

async fn download_attachment(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Response, core::CoreError> {
    let caller = authenticate_caller(&state, &headers)?;
    let stored_name: String = {
        let db = state.db.lock().unwrap();
        if !core::can_access_attachment(&db, &caller, id)? {
            return Err(core::CoreError::Forbidden(
                "lampiran bukan untuk agent ini".into(),
            ));
        }
        db.query_row("SELECT stored_name FROM attachments WHERE id = ?1", params![id], |r| r.get(0))
            .map_err(|_| core::CoreError::NotFound("lampiran tidak ditemukan".into()))?
    };
    let data = std::fs::read(state.cfg.attachments_dir.join(stored_name))
        .map_err(|_| core::CoreError::NotFound("lampiran tidak ditemukan".into()))?;
    Ok(([(header::CONTENT_TYPE, "application/octet-stream")], data).into_response())
}

#[derive(Deserialize)]
struct WsQuery {
    token: String,
    last_message_id: Option<i64>,
}

async fn ws_handler(
    State(state): State<AppState>,
    Query(q): Query<WsQuery>,
    ws: WebSocketUpgrade,
) -> Result<Response, StatusCode> {
    let mut headers = HeaderMap::new();
    let auth_val = format!("Bearer {}", q.token)
        .parse()
        .map_err(|_| StatusCode::UNAUTHORIZED)?;
    headers.insert(header::AUTHORIZATION, auth_val);
    let caller = {
        let db = state.db.lock().unwrap();
        auth::authenticate(&db, &state.cfg.admin_token, &headers)?
    };
    auth::require_owner(&caller)?;
    let since = q.last_message_id.unwrap_or(0);
    Ok(ws.on_upgrade(move |socket| ws_session(socket, state, since)))
}

async fn ws_session(socket: WebSocket, state: AppState, since: i64) {
    let (mut sender, mut receiver) = socket.split();
    let missed = {
        let db = state.db.lock().unwrap();
        core::list_messages_for_owner(&db, since, 500).unwrap_or_default()
    };
    for msg in missed {
        let text = serde_json::json!({"type": "message.created", "message": msg}).to_string();
        if sender.send(Message::Text(text.into())).await.is_err() {
            return;
        }
    }
    let mut rx = state.events.subscribe();
    loop {
        tokio::select! {
            event = rx.recv() => {
                match event {
                    Ok(text) => {
                        if sender.send(Message::Text(text.into())).await.is_err() { break; }
                    }
                    Err(_) => break,
                }
            }
            incoming = receiver.next() => {
                match incoming {
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(_)) => {}
                    Some(Err(_)) => break,
                }
            }
        }
    }
}
