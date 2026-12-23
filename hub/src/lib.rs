pub mod agents_runner;
pub mod api;
pub mod auth;
pub mod core;
pub mod cron;
pub mod db;
pub mod group;
pub mod mcp;
pub mod routing;
pub mod skills;
pub mod supabase;
pub mod tasks;
pub mod workspace;
pub mod ws;

use axum::{
    extract::{Path, State},
    http::HeaderMap,
    routing::{delete, get, post},
    Json, Router,
};
use rusqlite::Connection;
use serde::Deserialize;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tokio::sync::broadcast;

#[derive(Clone)]
pub struct Config {
    pub db_path: PathBuf,
    pub attachments_dir: PathBuf,
    pub admin_token: String,
    pub max_attachment_bytes: usize,
    pub supabase: Option<supabase::SupabaseConfig>,
}

#[derive(Clone)]
pub struct AppState {
    pub db: Arc<Mutex<Connection>>,
    pub cfg: Config,
    pub events: broadcast::Sender<String>,
    pub mcp_sessions: mcp::McpSessionStore,
    pub group_stops: group::StopRegistry,
}

pub fn emit(state: &AppState, value: serde_json::Value) {
    let _ = state.events.send(value.to_string());
}

fn require_owner_req(state: &AppState, headers: &HeaderMap) -> Result<(), crate::core::CoreError> {
    let db = state.db.lock().unwrap();
    let caller = auth::authenticate(&db, &state.cfg.admin_token, headers)
        .map_err(|_| crate::core::CoreError::Unauthorized)?;
    auth::require_owner(&caller)
        .map_err(|_| crate::core::CoreError::Forbidden("khusus owner".into()))?;
    Ok(())
}

#[derive(Deserialize)]
struct ParseSkillReq {
    text: String,
}

async fn parse_skill_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ParseSkillReq>,
) -> Result<Json<skills::SkillDoc>, crate::core::CoreError> {
    require_owner_req(&state, &headers)?;
    skills::parse(&input.text)
        .map(Json)
        .map_err(|e| crate::core::CoreError::BadRequest(e.to_string()))
}

#[derive(Deserialize)]
struct ComposeSkillReq {
    skill: Option<skills::SkillDoc>,
    message: String,
}

async fn compose_skill_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ComposeSkillReq>,
) -> Result<Json<serde_json::Value>, crate::core::CoreError> {
    require_owner_req(&state, &headers)?;
    Ok(Json(serde_json::json!({
        "text": skills::compose(input.skill.as_ref(), &input.message)
    })))
}

#[derive(Deserialize)]
struct HandoffReq {
    messages: Vec<(String, String)>,
}

async fn handoff_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<HandoffReq>,
) -> Result<Json<serde_json::Value>, crate::core::CoreError> {
    require_owner_req(&state, &headers)?;
    Ok(Json(serde_json::json!({
        "text": skills::handoff(&input.messages)
    })))
}

#[derive(Deserialize)]
struct GroupTurnReq {
    group: group::GroupSpec,
    member: String,
    question_id: String,
    question: String,
    names: Vec<(String, String)>,
    #[serde(default)]
    discuss: bool,
}

async fn group_turn_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<GroupTurnReq>,
) -> Result<Json<serde_json::Value>, crate::core::CoreError> {
    require_owner_req(&state, &headers)?;
    let follow = if input.discuss {
        Some(group::DISCUSS)
    } else {
        input.group.mode.follow_prompt()
    };
    let turn = group::turn(
        &input.group,
        &input.member,
        &input.question_id,
        &input.question,
        &input.names,
        follow,
    )
    .ok_or_else(|| crate::core::CoreError::NotFound("pesan pertanyaan tidak ditemukan".into()))?;
    Ok(Json(serde_json::json!(turn)))
}

async fn group_stop_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, crate::core::CoreError> {
    require_owner_req(&state, &headers)?;
    state.group_stops.stop(&id);
    emit(&state, serde_json::json!({"type": "group.stopped", "group_id": id}));
    Ok(Json(serde_json::json!({"stopped": id})))
}

#[derive(Deserialize)]
struct AskExternalReq {
    agent: agents_runner::ExternalAgent,
    text: String,
}

async fn ask_external_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<AskExternalReq>,
) -> Result<Json<serde_json::Value>, crate::core::CoreError> {
    require_owner_req(&state, &headers)?;
    let sandbox = std::env::temp_dir().join("ruang-noir-empty-agent");
    let reply = agents_runner::ask(&input.agent, &sandbox, &input.text)
        .await
        .map_err(crate::core::CoreError::BadRequest)?;
    Ok(Json(serde_json::json!({ "reply": reply })))
}

pub fn build_app(cfg: Config) -> Result<Router, Box<dyn std::error::Error>> {
    std::fs::create_dir_all(&cfg.attachments_dir)?;
    let conn = db::open_db(&cfg.db_path)?;
    let (events, _) = broadcast::channel(256);
    let state = AppState {
        db: Arc::new(Mutex::new(conn)),
        cfg,
        events,
        mcp_sessions: mcp::new_session_store(),
        group_stops: group::StopRegistry::default(),
    };
    cron::spawn_cron_runner(state.clone());
    Ok(Router::new()
        .route("/", get(api::index_ui))
        .route("/health", get(api::health))
        .route("/messages", post(api::post_message_handler).get(api::list_messages_handler))
        .route("/decisions", post(api::post_decision_handler))
        .route("/decisions/{id}/choose", post(api::choose_decision_handler))
        .route("/decisions/{id}/resolve", post(api::resolve_decision_handler))
        .route("/tasks", get(api::list_tasks_handler).post(api::create_task_handler))
        .route("/tasks/{id}/approve", post(api::approve_task_handler))
        .route("/tasks/{id}/reject", post(api::reject_task_handler))
        .route("/audit", get(api::list_audit_handler))
        .route("/rooms", get(api::list_rooms_handler))
        .route("/agent/poll", get(api::agent_poll_handler))
        .route("/agent/ack", post(api::agent_ack_handler))
        .route("/agent/status", post(api::agent_status_handler))
        .route("/admin/agents", get(api::list_admin_agents_handler))
        .route("/admin/agents/{agent_id}/token", post(api::rotate_agent_token_handler))
        .route("/admin/agents/{agent_id}/active", post(api::set_agent_active_handler))
        .route("/admin/agents/{agent_id}/scopes", post(api::set_agent_scopes_handler))
        .route("/pairing/codes", post(api::pairing_code_handler))
        .route("/pairing/redeem", post(api::pairing_redeem_handler))
        .route("/attachments", post(api::upload_attachment_handler))
        .route("/attachments/{id}", get(api::download_attachment_handler))
        .route("/attachments/{id}/signed-url", get(api::signed_url_attachment_handler))
        .route("/workspace/snapshot", get(workspace::snapshot_handler))
        .route("/workspace/skills", post(workspace::create_skill_handler))
        .route("/workspace/skills/parse", post(parse_skill_handler))
        .route("/workspace/skills/compose", post(compose_skill_handler))
        .route("/workspace/skills/{id}", delete(workspace::delete_skill_handler))
        .route("/workspace/prompts", post(workspace::create_prompt_handler))
        .route("/workspace/prompts/{id}", delete(workspace::delete_prompt_handler))
        .route("/workspace/handoff", post(handoff_handler))
        .route("/workspace/crons", post(workspace::create_cron_handler))
        .route("/workspace/crons/{id}/toggle", post(workspace::toggle_cron_handler))
        .route("/workspace/crons/{id}", delete(workspace::delete_cron_handler))
        .route("/workspace/accounts", post(workspace::upsert_account_handler))
        .route("/workspace/accounts/{id}", delete(workspace::delete_account_handler))
        .route("/workspace/agents/ask", post(ask_external_handler))
        .route("/groups/turn", post(group_turn_handler))
        .route("/groups/{id}/stop", post(group_stop_handler))
        .route("/ws", get(ws::ws_handler))
        .route("/agent/ws", get(ws::agent_ws_handler))
        .route("/mcp", post(mcp::mcp_post).get(mcp::mcp_get).delete(mcp::mcp_delete))
        .layer(tower_http::cors::CorsLayer::permissive())
        .with_state(state))
}
