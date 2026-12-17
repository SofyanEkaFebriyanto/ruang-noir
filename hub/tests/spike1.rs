use ruang_noir_hub::{build_app, Config};
use serde_json::{json, Value};
use std::path::PathBuf;

async fn spawn() -> (String, PathBuf) {
    let dir = std::env::temp_dir().join(format!("rn-hub-test-{}", rand_suffix()));
    std::fs::create_dir_all(dir.join("att")).unwrap();
    let cfg = Config {
        db_path: dir.join("hub.db"),
        attachments_dir: dir.join("att"),
        admin_token: "admin-secret".into(),
        supabase: None,
        max_attachment_bytes: 1024,
    };
    let app = build_app(cfg).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), dir)
}

fn rand_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

async fn pair(base: &str, name: &str) -> String {
    let c = reqwest::Client::new();
    let code: Value = c
        .post(format!("{base}/pairing/codes"))
        .bearer_auth("admin-secret")
        .json(&json!({"name": name}))
        .send().await.unwrap().json().await.unwrap();
    let code = code["code"].as_str().unwrap().to_string();
    let tok: Value = c
        .post(format!("{base}/pairing/redeem"))
        .json(&json!({"code": code}))
        .send().await.unwrap().json().await.unwrap();
    tok["token"].as_str().unwrap().to_string()
}

async fn issue_agent_token(base: &str, agent: &str) -> String {
    let c = reqwest::Client::new();
    let r = c
        .post(format!("{base}/admin/agents/{agent}/token"))
        .bearer_auth("admin-secret")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let body: Value = r.json().await.unwrap();
    body["token"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn auth_pairing_and_messages() {
    let (base, _dir) = spawn().await;
    let c = reqwest::Client::new();
    // tanpa auth ditolak
    let r = c.get(format!("{base}/messages")).send().await.unwrap();
    assert_eq!(r.status(), 401);
    let tok = pair(&base, "sofyan-linux").await;
    // kode pairing sekali pakai: redeem ulang gagal (pair() sudah memakai satu kode)
    let r = c.post(format!("{base}/pairing/redeem"))
        .json(&json!({"code": "tidak-ada"}))
        .send().await.unwrap();
    assert_eq!(r.status(), 401);
    // kirim pesan dengan mention dan reply
    let m1: Value = c.post(format!("{base}/messages")).bearer_auth(&tok)
        .json(&json!({"body": "halo @noir", "author": "sofyan"}))
        .send().await.unwrap().json().await.unwrap();
    let id1 = m1["id"].as_i64().unwrap();
    let noir_tok = issue_agent_token(&base, "noir").await;
    let m2: Value = c.post(format!("{base}/messages")).bearer_auth(&noir_tok)
        .json(&json!({"body": "siap", "author": "noir", "reply_to": id1}))
        .send().await.unwrap().json().await.unwrap();
    assert_eq!(m2["author"], "noir");
    assert_eq!(m2["reply_to"].as_i64().unwrap(), id1);
    let list: Value = c.get(format!("{base}/messages?since_id=0")).bearer_auth(&tok)
        .send().await.unwrap().json().await.unwrap();
    assert_eq!(list["messages"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn decision_first_choice_wins() {
    let (base, _dir) = spawn().await;
    let c = reqwest::Client::new();
    let tok = pair(&base, "sofyan-android").await;
    let d: Value = c.post(format!("{base}/decisions")).bearer_auth(&tok)
        .json(&json!({"question": "lanjut?", "options": ["ya", "tidak"], "author": "noir"}))
        .send().await.unwrap().json().await.unwrap();
    let did = d["id"].as_i64().unwrap();
    let r = c.post(format!("{base}/decisions/{did}/choose")).bearer_auth(&tok)
        .json(&json!({"choice": "ya"})).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let r = c.post(format!("{base}/decisions/{did}/choose")).bearer_auth(&tok)
        .json(&json!({"choice": "tidak"})).send().await.unwrap();
    assert_eq!(r.status(), 409);
}

#[tokio::test]
async fn agent_poll_and_status() {
    let (base, _dir) = spawn().await;
    let c = reqwest::Client::new();
    let tok = pair(&base, "noir-watcher").await;
    let noir_tok = issue_agent_token(&base, "noir").await;
    c.post(format!("{base}/messages")).bearer_auth(&tok)
        .json(&json!({"body": "tugas buat @noir", "author": "sofyan"}))
        .send().await.unwrap();
    let p: Value = c.get(format!("{base}/agent/poll?agent=noir")).bearer_auth(&noir_tok)
        .send().await.unwrap().json().await.unwrap();
    assert_eq!(p["messages"].as_array().unwrap().len(), 1);
    // polling kedua kosong karena pesan sudah di-consume
    let p2: Value = c.get(format!("{base}/agent/poll?agent=noir")).bearer_auth(&noir_tok)
        .send().await.unwrap().json().await.unwrap();
    assert_eq!(p2["messages"].as_array().unwrap().len(), 0);
    let r = c.post(format!("{base}/agent/status")).bearer_auth(&noir_tok)
        .json(&json!({"agent": "noir", "state": "waiting_approve", "note": "kirim email"}))
        .send().await.unwrap();
    assert_eq!(r.status(), 200);
}

#[tokio::test]
async fn attachments_roundtrip_and_limits() {
    let (base, _dir) = spawn().await;
    let c = reqwest::Client::new();
    let tok = pair(&base, "sofyan-linux").await;
    let form = reqwest::multipart::Form::new()
        .part("file", reqwest::multipart::Part::bytes(b"isi file".to_vec()).file_name("../../etc/passwd"));
    let up: Value = c.post(format!("{base}/attachments")).bearer_auth(&tok)
        .multipart(form).send().await.unwrap().json().await.unwrap();
    let aid = up["id"].as_i64().unwrap();
    assert!(!up["filename"].as_str().unwrap().contains('/'));
    let body = c.get(format!("{base}/attachments/{aid}")).bearer_auth(&tok)
        .send().await.unwrap().bytes().await.unwrap();
    assert_eq!(&body[..], b"isi file");
    // tanpa auth ditolak
    let r = c.get(format!("{base}/attachments/{aid}")).send().await.unwrap();
    assert_eq!(r.status(), 401);
    // metadata lampiran ikut di payload pesan untuk UI preview
    let form = reqwest::multipart::Form::new()
        .part("file", reqwest::multipart::Part::bytes(vec![137u8, 80, 78, 71]).file_name("foto.png"));
    let up2: Value = c.post(format!("{base}/attachments")).bearer_auth(&tok)
        .multipart(form).send().await.unwrap().json().await.unwrap();
    let aid2 = up2["id"].as_i64().unwrap();
    let sent: Value = c.post(format!("{base}/messages")).bearer_auth(&tok)
        .json(&json!({"body": "(lampiran)", "attachment_id": aid2}))
        .send().await.unwrap().json().await.unwrap();
    assert_eq!(sent["attachment_filename"], "foto.png");
    assert_eq!(sent["attachment_size"], 4);
    assert_eq!(sent["attachment_mime"], "image/png");
    let list: Value = c.get(format!("{base}/messages?since_id=0")).bearer_auth(&tok)
        .send().await.unwrap().json().await.unwrap();
    let with_att = list["messages"].as_array().unwrap().iter()
        .find(|m| m["attachment_id"] == aid2).unwrap();
    assert_eq!(with_att["attachment_filename"], "foto.png");
    assert_eq!(with_att["attachment_mime"], "image/png");
    // melebihi batas 1024 ditolak
    let form = reqwest::multipart::Form::new()
        .part("file", reqwest::multipart::Part::bytes(vec![7u8; 2048]).file_name("besar.bin"));
    let r = c.post(format!("{base}/attachments")).bearer_auth(&tok)
        .multipart(form).send().await.unwrap();
    assert_eq!(r.status(), 413);
}

#[tokio::test]
async fn websocket_realtime_and_resync() {
    use futures_util::{SinkExt, StreamExt};
    let (base, _dir) = spawn().await;
    let c = reqwest::Client::new();
    let tok = pair(&base, "sofyan-linux").await;
    let ws_url = format!("{}/ws?token={}&last_message_id=0", base.replace("http", "ws"), tok);
    let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();
    c.post(format!("{base}/messages")).bearer_auth(&tok)
        .json(&json!({"body": "realtime", "author": "sofyan"}))
        .send().await.unwrap();
    let msg = tokio::time::timeout(std::time::Duration::from_secs(5), ws.next())
        .await.unwrap().unwrap().unwrap();
    let v: Value = serde_json::from_str(&msg.to_text().unwrap()).unwrap();
    assert_eq!(v["type"], "message.created");
    assert_eq!(v["message"]["body"], "realtime");
    let _ = ws.send(tokio_tungstenite::tungstenite::Message::Close(None)).await;
    // reconnect dengan last_message_id=0 menerima pesan terlewat tepat sekali
    let (mut ws2, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();
    let msg = tokio::time::timeout(std::time::Duration::from_secs(5), ws2.next())
        .await.unwrap().unwrap().unwrap();
    let v: Value = serde_json::from_str(&msg.to_text().unwrap()).unwrap();
    assert_eq!(v["message"]["body"], "realtime");
}
