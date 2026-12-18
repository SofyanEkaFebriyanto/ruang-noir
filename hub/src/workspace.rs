use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use rusqlite::params;
use serde::Deserialize;

use crate::{
    auth::{authenticate, require_owner},
    core::{now, write_audit, CoreError},
    AppState,
};

fn auth_owner(state: &AppState, headers: &HeaderMap) -> Result<String, CoreError> {
    let db = state.db.lock().unwrap();
    let caller = authenticate(&db, &state.cfg.admin_token, headers).map_err(|code| match code {
        StatusCode::UNAUTHORIZED => CoreError::Unauthorized,
        StatusCode::FORBIDDEN => CoreError::Forbidden("akses ditolak".into()),
        _ => CoreError::Internal("kesalahan autentikasi".into()),
    })?;
    let actor = require_owner(&caller).map_err(|code| match code {
        StatusCode::FORBIDDEN => CoreError::Forbidden("akses khusus owner".into()),
        _ => CoreError::Unauthorized,
    })?;
    Ok(actor.to_string())
}

pub async fn snapshot_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, CoreError> {
    let _actor = auth_owner(&state, &headers)?;
    let db = state.db.lock().unwrap();

    let mut s_stmt = db.prepare(
        "SELECT id, name, description, content, updated_at FROM workspace_skills ORDER BY updated_at DESC, id DESC",
    )?;
    let skills: Vec<serde_json::Value> = s_stmt
        .query_map([], |r| {
            Ok(serde_json::json!({
                "id": r.get::<_, i64>(0)?,
                "name": r.get::<_, String>(1)?,
                "description": r.get::<_, String>(2)?,
                "content": r.get::<_, String>(3)?,
                "updated_at": r.get::<_, i64>(4)?,
            }))
        })?
        .filter_map(|r| r.ok())
        .collect();

    let mut p_stmt = db.prepare(
        "SELECT id, label, text, created_at FROM workspace_prompts ORDER BY id ASC",
    )?;
    let prompts: Vec<serde_json::Value> = p_stmt
        .query_map([], |r| {
            Ok(serde_json::json!({
                "id": r.get::<_, i64>(0)?,
                "label": r.get::<_, String>(1)?,
                "text": r.get::<_, String>(2)?,
                "created_at": r.get::<_, i64>(3)?,
            }))
        })?
        .filter_map(|r| r.ok())
        .collect();

    let mut c_stmt = db.prepare(
        "SELECT id, name, expr, prompt, enabled, last_run, created_at FROM workspace_crons ORDER BY id ASC",
    )?;
    let crons: Vec<serde_json::Value> = c_stmt
        .query_map([], |r| {
            Ok(serde_json::json!({
                "id": r.get::<_, i64>(0)?,
                "name": r.get::<_, String>(1)?,
                "expr": r.get::<_, String>(2)?,
                "prompt": r.get::<_, String>(3)?,
                "enabled": r.get::<_, i64>(4)? != 0,
                "last_run": r.get::<_, Option<i64>>(5)?,
                "created_at": r.get::<_, i64>(6)?,
            }))
        })?
        .filter_map(|r| r.ok())
        .collect();

    let mut a_stmt = db.prepare(
        "SELECT id, label, quota_used, quota_limit, status, updated_at FROM workspace_accounts ORDER BY id ASC",
    )?;
    let accounts: Vec<serde_json::Value> = a_stmt
        .query_map([], |r| {
            Ok(serde_json::json!({
                "id": r.get::<_, i64>(0)?,
                "label": r.get::<_, String>(1)?,
                "quota_used": r.get::<_, i64>(2)?,
                "quota_limit": r.get::<_, i64>(3)?,
                "status": r.get::<_, String>(4)?,
                "updated_at": r.get::<_, i64>(5)?,
            }))
        })?
        .filter_map(|r| r.ok())
        .collect();

    Ok(Json(serde_json::json!({
        "skills": skills,
        "prompts": prompts,
        "crons": crons,
        "accounts": accounts,
    })))
}

#[derive(Deserialize)]
pub struct SkillInput {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub content: String,
}

pub async fn create_skill_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<SkillInput>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let actor = auth_owner(&state, &headers)?;
    let name = input.name.trim();
    if name.is_empty() {
        return Err(CoreError::BadRequest("nama skill wajib diisi".into()));
    }
    let ts = now();
    let db = state.db.lock().unwrap();
    db.execute(
        "INSERT INTO workspace_skills(name, description, content, updated_at) VALUES(?1, ?2, ?3, ?4)",
        params![name, input.description.trim(), input.content, ts],
    )?;
    let id = db.last_insert_rowid();
    write_audit(&db, &actor, "workspace.skill_created", "skill", &id.to_string(), serde_json::json!({"name": name}))?;
    Ok(Json(serde_json::json!({"id": id, "name": name, "description": input.description.trim(), "content": input.content, "updated_at": ts})))
}

pub async fn delete_skill_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let actor = auth_owner(&state, &headers)?;
    let db = state.db.lock().unwrap();
    let changed = db.execute("DELETE FROM workspace_skills WHERE id = ?1", params![id])?;
    if changed == 0 {
        return Err(CoreError::NotFound("skill tidak ditemukan".into()));
    }
    write_audit(&db, &actor, "workspace.skill_deleted", "skill", &id.to_string(), serde_json::json!({}))?;
    Ok(Json(serde_json::json!({"deleted": id})))
}

#[derive(Deserialize)]
pub struct PromptInput {
    pub label: String,
    pub text: String,
}

pub async fn create_prompt_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<PromptInput>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let actor = auth_owner(&state, &headers)?;
    let label = input.label.trim();
    let text = input.text.trim();
    if label.is_empty() || text.is_empty() {
        return Err(CoreError::BadRequest("label dan isi prompt wajib diisi".into()));
    }
    let ts = now();
    let db = state.db.lock().unwrap();
    db.execute(
        "INSERT INTO workspace_prompts(label, text, created_at) VALUES(?1, ?2, ?3)",
        params![label, text, ts],
    )?;
    let id = db.last_insert_rowid();
    write_audit(&db, &actor, "workspace.prompt_created", "prompt", &id.to_string(), serde_json::json!({"label": label}))?;
    Ok(Json(serde_json::json!({"id": id, "label": label, "text": text, "created_at": ts})))
}

pub async fn delete_prompt_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let actor = auth_owner(&state, &headers)?;
    let db = state.db.lock().unwrap();
    let changed = db.execute("DELETE FROM workspace_prompts WHERE id = ?1", params![id])?;
    if changed == 0 {
        return Err(CoreError::NotFound("prompt tidak ditemukan".into()));
    }
    write_audit(&db, &actor, "workspace.prompt_deleted", "prompt", &id.to_string(), serde_json::json!({}))?;
    Ok(Json(serde_json::json!({"deleted": id})))
}

#[derive(Deserialize)]
pub struct CronInput {
    pub name: String,
    pub expr: String,
    pub prompt: String,
}

pub async fn create_cron_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<CronInput>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let actor = auth_owner(&state, &headers)?;
    let name = input.name.trim();
    let expr = input.expr.trim();
    let prompt = input.prompt.trim();
    if name.is_empty() || expr.is_empty() || prompt.is_empty() {
        return Err(CoreError::BadRequest("nama, jadwal cron, dan prompt wajib diisi".into()));
    }
    let ts = now();
    let db = state.db.lock().unwrap();
    db.execute(
        "INSERT INTO workspace_crons(name, expr, prompt, enabled, created_at) VALUES(?1, ?2, ?3, 1, ?4)",
        params![name, expr, prompt, ts],
    )?;
    let id = db.last_insert_rowid();
    write_audit(&db, &actor, "workspace.cron_created", "cron", &id.to_string(), serde_json::json!({"name": name, "expr": expr}))?;
    Ok(Json(serde_json::json!({"id": id, "name": name, "expr": expr, "prompt": prompt, "enabled": true, "created_at": ts})))
}

#[derive(Deserialize)]
pub struct ToggleCronInput {
    pub enabled: bool,
}

pub async fn toggle_cron_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(input): Json<ToggleCronInput>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let actor = auth_owner(&state, &headers)?;
    let db = state.db.lock().unwrap();
    let changed = db.execute(
        "UPDATE workspace_crons SET enabled = ?1 WHERE id = ?2",
        params![if input.enabled { 1 } else { 0 }, id],
    )?;
    if changed == 0 {
        return Err(CoreError::NotFound("jadwal cron tidak ditemukan".into()));
    }
    write_audit(&db, &actor, "workspace.cron_toggled", "cron", &id.to_string(), serde_json::json!({"enabled": input.enabled}))?;
    Ok(Json(serde_json::json!({"id": id, "enabled": input.enabled})))
}

pub async fn delete_cron_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let actor = auth_owner(&state, &headers)?;
    let db = state.db.lock().unwrap();
    let changed = db.execute("DELETE FROM workspace_crons WHERE id = ?1", params![id])?;
    if changed == 0 {
        return Err(CoreError::NotFound("jadwal cron tidak ditemukan".into()));
    }
    write_audit(&db, &actor, "workspace.cron_deleted", "cron", &id.to_string(), serde_json::json!({}))?;
    Ok(Json(serde_json::json!({"deleted": id})))
}

#[derive(Deserialize)]
pub struct AccountInput {
    pub label: String,
    #[serde(default)]
    pub quota_used: i64,
    #[serde(default = "default_limit")]
    pub quota_limit: i64,
    #[serde(default = "default_status")]
    pub status: String,
}

fn default_limit() -> i64 { 100 }
fn default_status() -> String { "aktif".into() }

pub async fn upsert_account_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<AccountInput>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let actor = auth_owner(&state, &headers)?;
    let label = input.label.trim();
    if label.is_empty() {
        return Err(CoreError::BadRequest("label akun wajib diisi".into()));
    }
    let ts = now();
    let db = state.db.lock().unwrap();
    let existing: Option<i64> = db
        .query_row("SELECT id FROM workspace_accounts WHERE label = ?1", params![label], |r| r.get(0))
        .ok();
    let id = if let Some(eid) = existing {
        db.execute(
            "UPDATE workspace_accounts SET quota_used = ?1, quota_limit = ?2, status = ?3, updated_at = ?4 WHERE id = ?5",
            params![input.quota_used, input.quota_limit, input.status.trim(), ts, eid],
        )?;
        eid
    } else {
        db.execute(
            "INSERT INTO workspace_accounts(label, quota_used, quota_limit, status, updated_at) VALUES(?1, ?2, ?3, ?4, ?5)",
            params![label, input.quota_used, input.quota_limit, input.status.trim(), ts],
        )?;
        db.last_insert_rowid()
    };
    write_audit(&db, &actor, "workspace.account_saved", "account", &id.to_string(), serde_json::json!({"label": label}))?;
    Ok(Json(serde_json::json!({
        "id": id, "label": label, "quota_used": input.quota_used,
        "quota_limit": input.quota_limit, "status": input.status.trim(), "updated_at": ts
    })))
}

pub async fn delete_account_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let actor = auth_owner(&state, &headers)?;
    let db = state.db.lock().unwrap();
    let changed = db.execute("DELETE FROM workspace_accounts WHERE id = ?1", params![id])?;
    if changed == 0 {
        return Err(CoreError::NotFound("akun tidak ditemukan".into()));
    }
    write_audit(&db, &actor, "workspace.account_deleted", "account", &id.to_string(), serde_json::json!({}))?;
    Ok(Json(serde_json::json!({"deleted": id})))
}
