use crate::auth::{authenticate, require_owner};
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
    Ok(ws.on_upgrade(move |socket| ws_session(socket, state, since)))
}

async fn ws_session(socket: WebSocket, state: AppState, since: i64) {
    let (mut sender, mut receiver) = socket.split();
    let missed = {
        let db = state.db.lock().unwrap();
        list_messages_for_owner(&db, since, 500, None).unwrap_or_default()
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
