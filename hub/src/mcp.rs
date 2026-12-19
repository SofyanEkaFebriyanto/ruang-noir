use crate::auth::{authenticate, random_hex, require_agent};
use crate::core::{
    ack_messages_for_agent, claim_task, consume_new_messages_for_agent, create_task,
    list_agents_public, list_rooms, list_tasks, now, peek_new_messages_for_agent,
    send_agent_message, update_task_agent, CoreError,
};
use crate::routing::TargetInput;
use crate::tasks::CreateTaskInput;
use crate::{emit, AppState};
use axum::{
    body::{Body, Bytes},
    extract::State,
    http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

#[derive(Clone, Debug)]
pub struct McpSession {
    pub session_id: String,
    pub agent_id: String,
    pub initialized: bool,
    pub last_active_at: i64,
}

pub type McpSessionStore = Arc<Mutex<HashMap<String, McpSession>>>;

pub fn new_session_store() -> McpSessionStore {
    Arc::new(Mutex::new(HashMap::new()))
}

pub fn invalidate_agent_sessions(store: &McpSessionStore, agent_id: &str) {
    let mut map = store.lock().unwrap();
    map.retain(|_, s| s.agent_id != agent_id);
}

#[derive(Deserialize)]
pub struct RpcRequest {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

fn rpc_ok(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn rpc_err(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message.into()}})
}

fn tool_ok(payload: Value) -> Value {
    json!({
        "content": [{"type": "text", "text": serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string())}],
        "isError": false
    })
}

fn tool_err(msg: impl Into<String>) -> Value {
    json!({
        "content": [{"type": "text", "text": msg.into()}],
        "isError": true
    })
}

fn authenticate_mcp_agent(state: &AppState, headers: &HeaderMap) -> Result<String, StatusCode> {
    let caller = {
        let db = state.db.lock().unwrap();
        authenticate(&db, &state.cfg.admin_token, headers)?
    };
    require_agent(&caller).map(|s| s.to_string())
}

fn session_id_header(headers: &HeaderMap) -> Option<String> {
    headers
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn validate_session(
    store: &McpSessionStore,
    headers: &HeaderMap,
    agent_id: &str,
    require_initialized: bool,
) -> Result<String, Response> {
    let Some(sid) = session_id_header(headers) else {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(rpc_err(Value::Null, -32000, "Mcp-Session-Id wajib diisi; panggil initialize dulu")),
        )
            .into_response());
    };
    let mut map = store.lock().unwrap();
    let Some(sess) = map.get_mut(&sid) else {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(rpc_err(Value::Null, -32001, "sesi MCP tidak ditemukan atau kedaluwarsa")),
        )
            .into_response());
    };
    if sess.agent_id != agent_id {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(rpc_err(Value::Null, -32002, "sesi MCP bukan milik agent ini")),
        )
            .into_response());
    }
    if require_initialized && !sess.initialized {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(rpc_err(Value::Null, -32003, "sesi MCP belum selesai initialize")),
        )
            .into_response());
    }
    sess.last_active_at = now();
    Ok(sid)
}

fn mcp_response(headers: &HeaderMap, status: StatusCode, body: Value, sid: Option<&str>) -> Response {
    let accept = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let wants_sse_only = accept.contains("text/event-stream") && !accept.contains("application/json");
    let mut res = if wants_sse_only {
        let payload = format!("event: message\ndata: {}\n\n", body);
        (status, [(header::CONTENT_TYPE, "text/event-stream")], payload).into_response()
    } else {
        (status, Json(body)).into_response()
    };
    if let Some(id) = sid {
        if let Ok(hv) = HeaderValue::from_str(id) {
            res.headers_mut()
                .insert(HeaderName::from_static("mcp-session-id"), hv);
        }
    }
    res
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "siapa_saya",
            "description": "Cek identitas agent yang terhubung dari token Bearer.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false}
        },
        {
            "name": "ambil_pesan_baru",
            "description": "Ambil pesan baru untuk agent ini. mode 'peek' tidak menandai terbaca (ack sesudah selesai proses pakai ack_pesan, aman dari crash); mode 'consume' (bawaan) langsung menandai terbaca. Opsional filter room/topik.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "mode": {"type": ["string", "null"], "enum": ["peek", "consume", null]},
                    "room": {"type": ["string", "null"]}
                }
            }
        },
        {
            "name": "ack_pesan",
            "description": "Tandai pesan hasil peek sebagai sudah diproses. Panggil hanya sesudah selesai memproses; tanpa ack pesan muncul lagi di poll berikutnya.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "message_ids": {"type": "array", "items": {"type": "integer"}}
                },
                "required": ["message_ids"]
            }
        },
        {
            "name": "daftar_topik",
            "description": "Lihat daftar room/topik proyek yang sudah punya pesan.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false}
        },
        {
            "name": "kirim_pesan",
            "description": "Kirim pesan ke 'owner', satu <agent_id>, daftar agent, atau 'semua'. Opsional room/topik proyek (slug huruf kecil, bawaan 'tim').",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ke": {"oneOf": [{"type": "string"}, {"type": "array", "items": {"type": "string"}}]},
                    "isi": {"type": "string"},
                    "reply_to": {"type": ["integer", "null"]},
                    "room": {"type": ["string", "null"]}
                },
                "required": ["ke", "isi"]
            }
        },
        {
            "name": "buat_tugas",
            "description": "Buat tugas baru untuk agent penerima sesuai wilayah (scope) yang diizinkan.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "untuk": {"type": "string"},
                    "judul": {"type": "string"},
                    "detail": {"type": "string"},
                    "wilayah": {"type": "string"},
                    "deadline": {"type": ["string", "null"]}
                },
                "required": ["untuk", "judul", "detail", "wilayah"]
            }
        },
        {
            "name": "ambil_tugas",
            "description": "Ambil tugas berstatus 'baru' yang ditujukan ke agent ini (id angka atau kode seperti RK-001).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": {"type": ["string", "integer"]}
                },
                "required": ["id"]
            }
        },
        {
            "name": "update_tugas",
            "description": "Geser status tugas milik agent ini mengikuti mesin status satu arah.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": {"type": ["string", "integer"]},
                    "status": {"type": "string"},
                    "hasil": {"type": ["string", "null"]},
                    "alasan": {"type": ["string", "null"]}
                },
                "required": ["id", "status"]
            }
        },
        {
            "name": "daftar_tugas",
            "description": "Lihat papan tugas bersama, opsional filter status atau hanya milik agent ini.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "status": {"type": ["string", "null"]},
                    "hanya_milik_saya": {"type": ["boolean", "null"]}
                }
            }
        },
        {
            "name": "daftar_agen",
            "description": "Lihat daftar anggota aktif tim dan wilayah kerja (tanpa token/rahasia).",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false}
        },
        {
            "name": "ambil_workspace",
            "description": "Ambil snapshot workspace (skills, prompts, crons, accounts) dari Hub.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false}
        },
        {
            "name": "simpan_skill",
            "description": "Simpan skill baru ke workspace_skills di Hub.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": {"type": "string"},
                    "description": {"type": "string"},
                    "content": {"type": "string"}
                },
                "required": ["name"],
                "additionalProperties": false
            }
        },
        {
            "name": "simpan_prompt",
            "description": "Simpan prompt cepat baru ke workspace_prompts di Hub.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "label": {"type": "string"},
                    "text": {"type": "string"}
                },
                "required": ["label", "text"],
                "additionalProperties": false
            }
        },
        {
            "name": "buat_cron",
            "description": "Buat jadwal cron UTC 5-field baru di workspace_crons Hub.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": {"type": "string"},
                    "expr": {"type": "string"},
                    "prompt": {"type": "string"}
                },
                "required": ["name", "expr", "prompt"],
                "additionalProperties": false
            }
        },
        {
            "name": "daftar_keputusan",
            "description": "Lihat daftar kartu keputusan (open dan resolved) di Hub.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "status": {"type": "string", "description": "Filter opsional: open atau resolved"}
                },
                "additionalProperties": false
            }
        },
        {
            "name": "buat_keputusan",
            "description": "Buat kartu keputusan baru di Hub (otomatis tampil di UI owner lewat WebSocket).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "question": {"type": "string"},
                    "options": {"type": "array", "items": {"type": "string"}, "minItems": 2}
                },
                "required": ["question", "options"],
                "additionalProperties": false
            }
        }
    ])
}

fn id_ref_from_value(v: Option<&Value>) -> Result<String, CoreError> {
    match v {
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(s.trim().to_string()),
        Some(Value::Number(n)) => Ok(n.to_string()),
        _ => Err(CoreError::BadRequest("parameter 'id' wajib diisi".into())),
    }
}

fn execute_tool(state: &AppState, agent_id: &str, name: &str, args: &Value) -> Value {
    match name {
        "siapa_saya" => {
            let db = state.db.lock().unwrap();
            match list_agents_public(&db, true) {
                Ok(agents) => match agents.into_iter().find(|a| a["agent_id"] == agent_id) {
                    Some(me) => tool_ok(me),
                    None => tool_err("profil agent tidak ditemukan"),
                },
                Err(e) => tool_err(e.message()),
            }
        }
        "ambil_pesan_baru" => {
            let room = args.get("room").and_then(|v| v.as_str());
            let mut db = state.db.lock().unwrap();
            let res = match args.get("mode").and_then(|v| v.as_str()) {
                Some("peek") => peek_new_messages_for_agent(&db, agent_id, room),
                None | Some("consume") => {
                    consume_new_messages_for_agent(&mut db, agent_id, room)
                }
                Some(other) => Err(CoreError::BadRequest(format!(
                    "mode tidak valid: {other} (peek atau consume)"
                ))),
            };
            match res {
                Ok(msgs) => tool_ok(json!({"messages": msgs})),
                Err(e) => tool_err(e.message()),
            }
        }
        "ack_pesan" => {
            let ids: Vec<i64> = match args.get("message_ids").cloned() {
                Some(v) => match serde_json::from_value(v) {
                    Ok(ids) => ids,
                    Err(_) => return tool_err("parameter 'message_ids' harus daftar angka"),
                },
                None => return tool_err("parameter 'message_ids' wajib diisi"),
            };
            let mut db = state.db.lock().unwrap();
            match ack_messages_for_agent(&mut db, agent_id, &ids) {
                Ok(v) => tool_ok(v),
                Err(e) => tool_err(e.message()),
            }
        }
        "daftar_topik" => {
            let db = state.db.lock().unwrap();
            match list_rooms(&db) {
                Ok(rooms) => tool_ok(json!({"rooms": rooms})),
                Err(e) => tool_err(e.message()),
            }
        }
        "kirim_pesan" => {
            let ke: TargetInput = match args.get("ke").cloned().and_then(|v| serde_json::from_value(v).ok()) {
                Some(k) => k,
                None => return tool_err("parameter 'ke' tidak valid"),
            };
            let isi = match args.get("isi").and_then(|v| v.as_str()) {
                Some(s) => s,
                None => return tool_err("parameter 'isi' wajib berupa string"),
            };
            let reply_to = args.get("reply_to").and_then(|v| v.as_i64());
            let room = args.get("room").and_then(|v| v.as_str());
            let res = {
                let mut db = state.db.lock().unwrap();
                send_agent_message(&mut db, agent_id, ke, isi, reply_to, room)
            };
            match res {
                Ok(msg) => {
                    emit(state, json!({"type": "message.created", "message": msg}));
                    tool_ok(json!(msg))
                }
                Err(e) => tool_err(e.message()),
            }
        }
        "buat_tugas" => {
            let input: CreateTaskInput = match serde_json::from_value(args.clone()) {
                Ok(v) => v,
                Err(e) => return tool_err(format!("argumen buat_tugas tidak valid: {e}")),
            };
            let res = {
                let mut db = state.db.lock().unwrap();
                create_task(&mut db, agent_id, input)
            };
            match res {
                Ok(task) => {
                    emit(state, json!({"type": "task.created", "task": task}));
                    tool_ok(json!(task))
                }
                Err(e) => tool_err(e.message()),
            }
        }
        "ambil_tugas" => {
            let id_ref = match id_ref_from_value(args.get("id")) {
                Ok(r) => r,
                Err(e) => return tool_err(e.message()),
            };
            let res = {
                let mut db = state.db.lock().unwrap();
                claim_task(&mut db, agent_id, &id_ref)
            };
            match res {
                Ok(task) => {
                    emit(state, json!({"type": "task.updated", "task": task}));
                    tool_ok(json!(task))
                }
                Err(e) => tool_err(e.message()),
            }
        }
        "update_tugas" => {
            let id_ref = match id_ref_from_value(args.get("id")) {
                Ok(r) => r,
                Err(e) => return tool_err(e.message()),
            };
            let Some(status) = args.get("status").and_then(|v| v.as_str()) else {
                return tool_err("parameter 'status' wajib diisi");
            };
            let hasil = args.get("hasil").and_then(|v| v.as_str());
            let alasan = args.get("alasan").and_then(|v| v.as_str());
            let res = {
                let mut db = state.db.lock().unwrap();
                update_task_agent(&mut db, agent_id, &id_ref, status, hasil, alasan)
            };
            match res {
                Ok(out) => {
                    if let Some(dec) = out.linked_decision {
                        emit(state, dec);
                    }
                    emit(state, json!({"type": "task.updated", "task": out.task}));
                    tool_ok(json!(out.task))
                }
                Err(e) => tool_err(e.message()),
            }
        }
        "daftar_tugas" => {
            let status = args.get("status").and_then(|v| v.as_str());
            let mine = args
                .get("hanya_milik_saya")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let assignee = if mine { Some(agent_id) } else { None };
            let db = state.db.lock().unwrap();
            match list_tasks(&db, status, assignee) {
                Ok(tasks) => tool_ok(json!({"tasks": tasks})),
                Err(e) => tool_err(e.message()),
            }
        }
        "daftar_agen" => {
            let db = state.db.lock().unwrap();
            match list_agents_public(&db, false) {
                Ok(agents) => tool_ok(json!({"agents": agents})),
                Err(e) => tool_err(e.message()),
            }
        }
        "ambil_workspace" => {
            let db = state.db.lock().unwrap();
            let skills = db.prepare("SELECT id, name, description, content, updated_at FROM workspace_skills ORDER BY id DESC")
                .and_then(|mut s| {
                    s.query_map([], |r| Ok(json!({"id": r.get::<_,i64>(0)?, "name": r.get::<_,String>(1)?, "description": r.get::<_,String>(2)?, "content": r.get::<_,String>(3)?, "updated_at": r.get::<_,i64>(4)?})))
                        .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())
                }).unwrap_or_default();
            let prompts = db.prepare("SELECT id, label, text, created_at FROM workspace_prompts ORDER BY id DESC")
                .and_then(|mut s| {
                    s.query_map([], |r| Ok(json!({"id": r.get::<_,i64>(0)?, "label": r.get::<_,String>(1)?, "text": r.get::<_,String>(2)?, "created_at": r.get::<_,i64>(3)?})))
                        .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())
                }).unwrap_or_default();
            let crons = db.prepare("SELECT id, name, expr, prompt, enabled, last_run, created_at FROM workspace_crons ORDER BY id DESC")
                .and_then(|mut s| {
                    s.query_map([], |r| Ok(json!({"id": r.get::<_,i64>(0)?, "name": r.get::<_,String>(1)?, "expr": r.get::<_,String>(2)?, "prompt": r.get::<_,String>(3)?, "enabled": r.get::<_,i64>(4)? != 0, "last_run": r.get::<_,Option<i64>>(5)?, "created_at": r.get::<_,i64>(6)?})))
                        .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())
                }).unwrap_or_default();
            let accounts = db.prepare("SELECT id, label, quota_used, quota_limit, status, updated_at FROM workspace_accounts ORDER BY id ASC")
                .and_then(|mut s| {
                    s.query_map([], |r| Ok(json!({"id": r.get::<_,i64>(0)?, "label": r.get::<_,String>(1)?, "quota_used": r.get::<_,i64>(2)?, "quota_limit": r.get::<_,i64>(3)?, "status": r.get::<_,String>(4)?, "updated_at": r.get::<_,i64>(5)?})))
                        .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())
                }).unwrap_or_default();
            tool_ok(json!({"skills": skills, "prompts": prompts, "crons": crons, "accounts": accounts}))
        }
        "simpan_skill" => {
            let name = args.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
            if name.is_empty() { return tool_err("parameter 'name' wajib diisi"); }
            let desc = args.get("description").and_then(|v| v.as_str()).unwrap_or("").trim();
            let content = args.get("content").and_then(|v| v.as_str()).unwrap_or("");
            let ts = now();
            let db = state.db.lock().unwrap();
            match db.execute("INSERT INTO workspace_skills(name, description, content, updated_at) VALUES(?1, ?2, ?3, ?4)", rusqlite::params![name, desc, content, ts]) {
                Ok(_) => {
                    let id = db.last_insert_rowid();
                    let _ = crate::core::write_audit(&db, agent_id, "mcp.skill_created", "skill", &id.to_string(), json!({"name": name}));
                    tool_ok(json!({"id": id, "name": name, "description": desc, "content": content, "updated_at": ts}))
                }
                Err(e) => tool_err(e.to_string()),
            }
        }
        "simpan_prompt" => {
            let label = args.get("label").and_then(|v| v.as_str()).unwrap_or("").trim();
            let text = args.get("text").and_then(|v| v.as_str()).unwrap_or("").trim();
            if label.is_empty() || text.is_empty() { return tool_err("parameter 'label' dan 'text' wajib diisi"); }
            let ts = now();
            let db = state.db.lock().unwrap();
            match db.execute("INSERT INTO workspace_prompts(label, text, created_at) VALUES(?1, ?2, ?3)", rusqlite::params![label, text, ts]) {
                Ok(_) => {
                    let id = db.last_insert_rowid();
                    let _ = crate::core::write_audit(&db, agent_id, "mcp.prompt_created", "prompt", &id.to_string(), json!({"label": label}));
                    tool_ok(json!({"id": id, "label": label, "text": text, "created_at": ts}))
                }
                Err(e) => tool_err(e.to_string()),
            }
        }
        "buat_cron" => {
            let name = args.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
            let expr = args.get("expr").and_then(|v| v.as_str()).unwrap_or("").trim();
            let prompt = args.get("prompt").and_then(|v| v.as_str()).unwrap_or("").trim();
            if name.is_empty() || expr.is_empty() || prompt.is_empty() { return tool_err("parameter 'name', 'expr', dan 'prompt' wajib diisi"); }
            let ts = now();
            let db = state.db.lock().unwrap();
            match db.execute("INSERT INTO workspace_crons(name, expr, prompt, enabled, created_at) VALUES(?1, ?2, ?3, 1, ?4)", rusqlite::params![name, expr, prompt, ts]) {
                Ok(_) => {
                    let id = db.last_insert_rowid();
                    let _ = crate::core::write_audit(&db, agent_id, "mcp.cron_created", "cron", &id.to_string(), json!({"name": name, "expr": expr}));
                    tool_ok(json!({"id": id, "name": name, "expr": expr, "prompt": prompt, "enabled": true, "created_at": ts}))
                }
                Err(e) => tool_err(e.to_string()),
            }
        }
        "daftar_keputusan" => {
            let status = args.get("status").and_then(|v| v.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
            let db = state.db.lock().unwrap();
            let sql = if status.is_some() {
                "SELECT id, question, options, author, chosen, chosen_by, chosen_at, status, created_at FROM decisions WHERE status = ?1 ORDER BY id DESC"
            } else {
                "SELECT id, question, options, author, chosen, chosen_by, chosen_at, status, created_at FROM decisions ORDER BY id DESC"
            };
            let res = db.prepare(sql).and_then(|mut s| {
                let mapper = |r: &rusqlite::Row<'_>| {
                    let opts_raw: String = r.get(2)?;
                    let opts: Value = serde_json::from_str(&opts_raw).unwrap_or_else(|_| json!([]));
                    Ok(json!({
                        "id": r.get::<_,i64>(0)?,
                        "question": r.get::<_,String>(1)?,
                        "options": opts,
                        "author": r.get::<_,String>(3)?,
                        "chosen": r.get::<_,Option<String>>(4)?,
                        "chosen_by": r.get::<_,Option<String>>(5)?,
                        "chosen_at": r.get::<_,Option<i64>>(6)?,
                        "status": r.get::<_,String>(7)?,
                        "created_at": r.get::<_,i64>(8)?
                    }))
                };
                if let Some(ref st) = status {
                    s.query_map(rusqlite::params![st], mapper).and_then(|rows| rows.collect::<Result<Vec<_>, _>>())
                } else {
                    s.query_map([], mapper).and_then(|rows| rows.collect::<Result<Vec<_>, _>>())
                }
            });
            match res {
                Ok(decisions) => tool_ok(json!({"decisions": decisions})),
                Err(e) => tool_err(e.to_string()),
            }
        }
        "buat_keputusan" => {
            let question = args.get("question").and_then(|v| v.as_str()).unwrap_or("").trim();
            let options: Vec<String> = args.get("options")
                .and_then(|v| v.as_array())
                .map(|arr| arr.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect())
                .unwrap_or_default();
            if question.is_empty() || options.len() < 2 {
                return tool_err("parameter 'question' dan minimal 2 'options' wajib diisi");
            }
            let opts_json = serde_json::to_string(&options).unwrap_or_else(|_| "[]".into());
            let ts = now();
            let created = {
                let db = state.db.lock().unwrap();
                match db.execute(
                    "INSERT INTO decisions(question, options, author, status, created_at) VALUES(?1, ?2, ?3, 'open', ?4)",
                    rusqlite::params![question, opts_json, agent_id, ts]
                ) {
                    Ok(_) => {
                        let id = db.last_insert_rowid();
                        let _ = crate::core::write_audit(&db, agent_id, "mcp.decision_created", "decision", &id.to_string(), json!({"question": question}));
                        Ok(json!({"id": id, "question": question, "options": options, "author": agent_id, "status": "open", "created_at": ts}))
                    }
                    Err(e) => Err(e.to_string()),
                }
            };
            match created {
                Ok(dec) => {
                    emit(state, json!({"type": "decision.created", "decision": dec}));
                    tool_ok(dec)
                }
                Err(e) => tool_err(e),
            }
        }
        other => tool_err(format!("tool tidak dikenal: {other}")),
    }
}

pub async fn mcp_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<RpcRequest>,
) -> Response {
    let agent_id = match authenticate_mcp_agent(&state, &headers) {
        Ok(id) => id,
        Err(code) => return code.into_response(),
    };
    let rpc_id = req.id.clone().unwrap_or(Value::Null);

    match req.method.as_str() {
        "initialize" => {
            let requested = req
                .params
                .get("protocolVersion")
                .and_then(|v| v.as_str())
                .unwrap_or("2025-03-26");
            let version = match requested {
                "2024-11-05" | "2025-03-26" => requested,
                _ => "2025-03-26",
            };
            let sid = random_hex(32);
            {
                let mut map = state.mcp_sessions.lock().unwrap();
                map.insert(
                    sid.clone(),
                    McpSession {
                        session_id: sid.clone(),
                        agent_id,
                        initialized: false,
                        last_active_at: now(),
                    },
                );
            }
            let body = rpc_ok(
                rpc_id,
                json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "ruang-noir-hub", "version": "0.2.0"}
                }),
            );
            mcp_response(&headers, StatusCode::OK, body, Some(&sid))
        }
        "notifications/initialized" => {
            let sid = match validate_session(&state.mcp_sessions, &headers, &agent_id, false) {
                Ok(s) => s,
                Err(resp) => return resp,
            };
            {
                let mut map = state.mcp_sessions.lock().unwrap();
                if let Some(s) = map.get_mut(&sid) {
                    s.initialized = true;
                }
            }
            StatusCode::ACCEPTED.into_response()
        }
        "ping" => {
            if let Err(resp) = validate_session(&state.mcp_sessions, &headers, &agent_id, true) {
                return resp;
            }
            mcp_response(&headers, StatusCode::OK, rpc_ok(rpc_id, json!({})), None)
        }
        "tools/list" => {
            if let Err(resp) = validate_session(&state.mcp_sessions, &headers, &agent_id, true) {
                return resp;
            }
            mcp_response(
                &headers,
                StatusCode::OK,
                rpc_ok(rpc_id, json!({"tools": tool_definitions()})),
                None,
            )
        }
        "tools/call" => {
            if let Err(resp) = validate_session(&state.mcp_sessions, &headers, &agent_id, true) {
                return resp;
            }
            let Some(tool_name) = req.params.get("name").and_then(|v| v.as_str()) else {
                return mcp_response(
                    &headers,
                    StatusCode::BAD_REQUEST,
                    rpc_err(rpc_id, -32602, "params.name wajib diisi"),
                    None,
                );
            };
            let args = req.params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            let res = execute_tool(&state, &agent_id, tool_name, &args);
            mcp_response(&headers, StatusCode::OK, rpc_ok(rpc_id, res), None)
        }
        other => {
            if let Err(resp) = validate_session(&state.mcp_sessions, &headers, &agent_id, true) {
                return resp;
            }
            mcp_response(
                &headers,
                StatusCode::OK,
                rpc_err(rpc_id, -32601, format!("method tidak ditemukan: {other}")),
                None,
            )
        }
    }
}

pub async fn mcp_get(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let agent_id = match authenticate_mcp_agent(&state, &headers) {
        Ok(id) => id,
        Err(code) => return code.into_response(),
    };
    if let Err(resp) = validate_session(&state.mcp_sessions, &headers, &agent_id, false) {
        return resp;
    }
    let stream = futures_util::stream::once(async {
        Ok::<Bytes, std::convert::Infallible>(Bytes::from_static(b": keepalive\n\n"))
    })
    .chain(futures_util::stream::pending());
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/event-stream"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        Body::from_stream(stream),
    )
        .into_response()
}

pub async fn mcp_delete(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let agent_id = match authenticate_mcp_agent(&state, &headers) {
        Ok(id) => id,
        Err(code) => return code.into_response(),
    };
    let sid = match validate_session(&state.mcp_sessions, &headers, &agent_id, false) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    state.mcp_sessions.lock().unwrap().remove(&sid);
    StatusCode::NO_CONTENT.into_response()
}
