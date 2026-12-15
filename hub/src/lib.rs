use axum::{
    extract::{ws::{Message, WebSocket, WebSocketUpgrade}, Multipart, Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use futures_util::{SinkExt, StreamExt};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tokio::sync::broadcast;

pub mod auth;
pub mod db;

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

#[derive(Serialize, Deserialize, Clone)]
pub struct ChatMessage {
    pub id: i64,
    pub room: String,
    pub author: String,
    pub body: String,
    pub reply_to: Option<i64>,
    pub attachment_id: Option<i64>,
    pub created_at: i64,
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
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

// Spike 1 compat (Task 1): map Caller to String until Task 2 splits handlers.
fn auth_client(state: &AppState, headers: &HeaderMap) -> Result<String, StatusCode> {
    let db = state.db.lock().unwrap();
    match auth::authenticate(&db, &state.cfg.admin_token, headers)? {
        auth::Caller::Owner { actor, .. } => Ok(actor),
        auth::Caller::Agent { agent_id } => Ok(agent_id),
    }
}

async fn list_admin_agents(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let db = state.db.lock().unwrap();
    let caller = auth::authenticate(&db, &state.cfg.admin_token, &headers)?;
    auth::require_admin(&caller)?;
    let agents = {
        let mut stmt = db
            .prepare(
                "SELECT agent_id, display_name, role, color, agent_type, scopes, task_prefix, poll_interval_minutes, is_active
                 FROM agents ORDER BY agent_id ASC",
            )
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let rows = stmt
            .query_map([], |row| {
                let scopes_raw: String = row.get(5)?;
                let scopes: serde_json::Value =
                    serde_json::from_str(&scopes_raw).unwrap_or_default();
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
            })
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        rows.filter_map(|r| r.ok()).collect::<Vec<serde_json::Value>>()
    };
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
    db.execute(
        "INSERT INTO audit_log(actor_id, action, target_type, target_id, detail, created_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
        params![actor, "agent.token_rotated", "agent", agent_id, "{}", now()],
    )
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
    db.execute(
        "INSERT INTO audit_log(actor_id, action, target_type, target_id, detail, created_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            actor,
            "agent.active_changed",
            "agent",
            agent_id,
            serde_json::json!({"is_active": input.is_active}).to_string(),
            now()
        ],
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({"agent_id": agent_id, "is_active": input.is_active})))
}

fn emit(state: &AppState, value: serde_json::Value) {
    let _ = state.events.send(value.to_string());
}

fn row_message(row: &rusqlite::Row) -> rusqlite::Result<ChatMessage> {
    Ok(ChatMessage {
        id: row.get(0)?,
        room: row.get(1)?,
        author: row.get(2)?,
        body: row.get(3)?,
        reply_to: row.get(4)?,
        attachment_id: row.get(5)?,
        created_at: row.get(6)?,
    })
}

fn fetch_messages(db: &Connection, since_id: i64, limit: i64) -> Vec<ChatMessage> {
    let mut stmt = db
        .prepare(
            "SELECT id, room, author, body, reply_to, attachment_id, created_at
             FROM messages WHERE id > ?1 ORDER BY id ASC LIMIT ?2",
        )
        .unwrap();
    let rows = stmt.query_map(params![since_id, limit], row_message).unwrap();
    rows.filter_map(|r| r.ok()).collect()
}

#[derive(Deserialize)]
struct PostMessage {
    body: String,
    author: String,
    reply_to: Option<i64>,
    attachment_id: Option<i64>,
}

async fn post_message(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<PostMessage>,
) -> Result<Json<ChatMessage>, StatusCode> {
    auth_client(&state, &headers)?;
    let msg = {
        let db = state.db.lock().unwrap();
        db.execute(
            "INSERT INTO messages(room, author, body, reply_to, attachment_id, created_at)
             VALUES('tim', ?1, ?2, ?3, ?4, ?5)",
            params![input.author, input.body, input.reply_to, input.attachment_id, now()],
        )
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let id = db.last_insert_rowid();
        fetch_messages(&db, id - 1, 1).into_iter().next().unwrap()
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
) -> Result<Json<serde_json::Value>, StatusCode> {
    auth_client(&state, &headers)?;
    let db = state.db.lock().unwrap();
    let messages = fetch_messages(&db, q.since_id.unwrap_or(0), q.limit.unwrap_or(100));
    Ok(Json(serde_json::json!({"messages": messages})))
}

#[derive(Deserialize)]
struct PostDecision {
    question: String,
    options: Vec<String>,
    author: String,
}

async fn post_decision(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<PostDecision>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    auth_client(&state, &headers)?;
    let id = {
        let db = state.db.lock().unwrap();
        db.execute(
            "INSERT INTO decisions(question, options, author, created_at) VALUES(?1, ?2, ?3, ?4)",
            params![input.question, serde_json::to_string(&input.options).unwrap(), input.author, now()],
        )
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        db.last_insert_rowid()
    };
    let value = serde_json::json!({
        "type": "decision.created", "id": id, "question": input.question,
        "options": input.options, "author": input.author, "status": "open"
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
) -> Result<Json<serde_json::Value>, StatusCode> {
    let client = auth_client(&state, &headers)?;
    {
        let db = state.db.lock().unwrap();
        let changed = db
            .execute(
                "UPDATE decisions SET chosen = ?1, chosen_by = ?2, chosen_at = ?3, status = 'resolved'
                 WHERE id = ?4 AND status = 'open'",
                params![input.choice, client, now(), id],
            )
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        if changed == 0 {
            return Err(StatusCode::CONFLICT);
        }
    }
    let value = serde_json::json!({
        "type": "decision.resolved", "id": id, "chosen": input.choice, "chosen_by": client
    });
    emit(&state, value.clone());
    Ok(Json(value))
}

#[derive(Deserialize)]
struct PollQuery {
    agent: Option<String>,
}

async fn agent_poll(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<PollQuery>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    // Task 1 compat: default to caller identity when ?agent= omitted (Task 2 derives from Caller).
    let caller_id = auth_client(&state, &headers)?;
    let agent = match q.agent {
        Some(a) => a,
        None => caller_id,
    };
    let db = state.db.lock().unwrap();
    let since: i64 = db
        .query_row(
            "SELECT last_message_id FROM offsets WHERE agent = ?1",
            params![agent],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let messages = fetch_messages(&db, since, 100);
    if let Some(last) = messages.last() {
        db.execute(
            "INSERT INTO offsets(agent, last_message_id) VALUES(?1, ?2)
             ON CONFLICT(agent) DO UPDATE SET last_message_id = ?2",
            params![agent, last.id],
        )
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }
    let mut stmt = db
        .prepare("SELECT id, question, options, author, chosen, status FROM decisions ORDER BY id DESC LIMIT 20")
        .unwrap();
    let decisions: Vec<serde_json::Value> = stmt
        .query_map([], |row| {
            Ok(serde_json::json!({
                "id": row.get::<_, i64>(0)?,
                "question": row.get::<_, String>(1)?,
                "options": serde_json::from_str::<serde_json::Value>(&row.get::<_, String>(2)?).unwrap_or_default(),
                "author": row.get::<_, String>(3)?,
                "chosen": row.get::<_, Option<String>>(4)?,
                "status": row.get::<_, String>(5)?,
            }))
        })
        .unwrap()
        .filter_map(|r| r.ok())
        .collect();
    Ok(Json(serde_json::json!({"messages": messages, "decisions": decisions})))
}

#[derive(Deserialize)]
struct AgentStatus {
    agent: String,
    state: String,
    note: Option<String>,
}

async fn agent_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<AgentStatus>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    auth_client(&state, &headers)?;
    {
        let db = state.db.lock().unwrap();
        db.execute(
            "INSERT INTO agent_status(agent, state, note, updated_at) VALUES(?1, ?2, ?3, ?4)
             ON CONFLICT(agent) DO UPDATE SET state = ?2, note = ?3, updated_at = ?4",
            params![input.agent, input.state, input.note, now()],
        )
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }
    let value = serde_json::json!({
        "type": "agent_status.changed", "agent": input.agent,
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
        params![code, input.name, now() + 300],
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
            params![input.code, now()],
            |r| r.get(0),
        )
        .map_err(|_| StatusCode::UNAUTHORIZED)?;
    db.execute("UPDATE pairing_codes SET used = 1 WHERE code = ?1", params![input.code])
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let token = auth::random_hex(48);
    db.execute(
        "INSERT INTO clients(name, token_hash, last_seen) VALUES(?1, ?2, ?3)",
        params![name, auth::hash_token(&token), now()],
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({"token": token, "name": name})))
}

async fn upload_attachment(
    State(state): State<AppState>,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> Result<Json<serde_json::Value>, StatusCode> {
    auth_client(&state, &headers)?;
    while let Some(field) = multipart.next_field().await.map_err(|_| StatusCode::BAD_REQUEST)? {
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
        let data = field.bytes().await.map_err(|_| StatusCode::BAD_REQUEST)?;
        if data.len() > state.cfg.max_attachment_bytes {
            return Err(StatusCode::PAYLOAD_TOO_LARGE);
        }
        let stored_name = format!("{}-{}", auth::random_hex(16), filename);
        std::fs::write(state.cfg.attachments_dir.join(&stored_name), &data)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let db = state.db.lock().unwrap();
        db.execute(
            "INSERT INTO attachments(filename, stored_name, size, created_at) VALUES(?1, ?2, ?3, ?4)",
            params![filename, stored_name, data.len() as i64, now()],
        )
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let id = db.last_insert_rowid();
        return Ok(Json(serde_json::json!({"id": id, "filename": filename, "size": data.len()})));
    }
    Err(StatusCode::BAD_REQUEST)
}

async fn download_attachment(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Response, StatusCode> {
    auth_client(&state, &headers)?;
    let stored_name: String = {
        let db = state.db.lock().unwrap();
        db.query_row("SELECT stored_name FROM attachments WHERE id = ?1", params![id], |r| r.get(0))
            .map_err(|_| StatusCode::NOT_FOUND)?
    };
    let data = std::fs::read(state.cfg.attachments_dir.join(stored_name))
        .map_err(|_| StatusCode::NOT_FOUND)?;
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
    headers.insert(
        header::AUTHORIZATION,
        format!("Bearer {}", q.token).parse().unwrap(),
    );
    auth_client(&state, &headers)?;
    let since = q.last_message_id.unwrap_or(0);
    Ok(ws.on_upgrade(move |socket| ws_session(socket, state, since)))
}

async fn ws_session(socket: WebSocket, state: AppState, since: i64) {
    let (mut sender, mut receiver) = socket.split();
    let missed = {
        let db = state.db.lock().unwrap();
        fetch_messages(&db, since, 500)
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
