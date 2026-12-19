use crate::auth::{authenticate, require_agent, require_owner};
use crate::core::list_messages_for_owner;
use crate::AppState;
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Query, State,
    },
    http::{header, HeaderMap, StatusCode},
    response::Response,
};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct WsQuery {
    pub token: String,
    pub last_message_id: Option<i64>,
}

pub async fn ws_handler(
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
        authenticate(&db, &state.cfg.admin_token, &headers)?
    };
    require_owner(&caller)?;
    let since = q.last_message_id.unwrap_or(0);
    Ok(ws.on_upgrade(move |socket| ws_session(socket, state, since, None)))
}

pub async fn agent_ws_handler(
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
        authenticate(&db, &state.cfg.admin_token, &headers)?
    };
    let agent_id = require_agent(&caller)?.to_lowercase();
    let since = q.last_message_id.unwrap_or(0);
    Ok(ws.on_upgrade(move |socket| ws_session(socket, state, since, Some(agent_id))))
}

fn event_allowed_for_agent(raw: &str, agent_id: &str) -> bool {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) else {
        return false;
    };
    let etype = val.get("type").and_then(|v| v.as_str()).unwrap_or("");
    if etype != "message.created" {
        return false;
    }
    let Some(msg) = val.get("message") else {
        return false;
    };
    let author = msg
        .get("author")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_lowercase();
    if author == agent_id {
        return false;
    }
    match msg.get("recipients").and_then(|v| v.as_array()) {
        Some(list) if !list.is_empty() => list.iter().any(|r| {
            let s = r.as_str().unwrap_or("").to_lowercase();
            s == agent_id || s == "all" || s == "semua"
        }),
        _ => true,
    }
}

async fn ws_session(socket: WebSocket, state: AppState, since: i64, agent_filter: Option<String>) {
    let (mut sender, mut receiver) = socket.split();
    let missed = {
        let db = state.db.lock().unwrap();
        list_messages_for_owner(&db, since, 500, None).unwrap_or_default()
    };
    for msg in missed {
        let text = serde_json::json!({"type": "message.created", "message": msg}).to_string();
        if let Some(ref agent_id) = agent_filter {
            if !event_allowed_for_agent(&text, agent_id) {
                continue;
            }
        }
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
                        if let Some(ref agent_id) = agent_filter {
                            if !event_allowed_for_agent(&text, agent_id) {
                                continue;
                            }
                        }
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

#[cfg(test)]
mod tests {
    use super::event_allowed_for_agent;

    #[test]
    fn agent_filter_respects_recipient_and_author() {
        let targeted = serde_json::json!({
            "type": "message.created",
            "message": {"author": "sofyan", "recipients": ["rakit"], "body": "ping"}
        })
        .to_string();
        assert!(event_allowed_for_agent(&targeted, "rakit"));
        assert!(!event_allowed_for_agent(&targeted, "kulik"));

        let self_msg = serde_json::json!({
            "type": "message.created",
            "message": {"author": "rakit", "recipients": ["all"], "body": "done"}
        })
        .to_string();
        assert!(!event_allowed_for_agent(&self_msg, "rakit"));
        assert!(event_allowed_for_agent(&self_msg, "kulik"));

        let task_evt = serde_json::json!({"type": "task.updated", "task": {}}).to_string();
        assert!(!event_allowed_for_agent(&task_evt, "rakit"));
    }
}
