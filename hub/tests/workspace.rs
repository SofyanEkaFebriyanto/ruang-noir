use ruang_noir_hub::{
    build_app,
    cron::{matches_expr, tick_due_crons, utc_parts},
    db, mcp, AppState, Config,
};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tokio::sync::broadcast;

fn temp_dir() -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("rn-ws-test-{nanos}"))
}

async fn spawn() -> (String, PathBuf) {
    let dir = temp_dir();
    std::fs::create_dir_all(dir.join("att")).unwrap();
    let cfg = Config {
        db_path: dir.join("hub.db"),
        attachments_dir: dir.join("att"),
        admin_token: "admin-secret".into(),
        supabase: None,
        max_attachment_bytes: 1024 * 1024,
    };
    let app = build_app(cfg).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), dir)
}

#[tokio::test]
async fn workspace_auth_guard_rejects_missing_and_wrong_tokens() {
    let (base, dir) = spawn().await;
    let c = reqwest::Client::new();

    let r1 = c.get(format!("{base}/workspace/snapshot")).send().await.unwrap();
    assert_eq!(r1.status().as_u16(), 401);

    let r2 = c
        .get(format!("{base}/workspace/snapshot"))
        .bearer_auth("wrong-token")
        .send()
        .await
        .unwrap();
    assert_eq!(r2.status().as_u16(), 401);

    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn workspace_full_crud_and_snapshot() {
    let (base, dir) = spawn().await;
    let c = reqwest::Client::new();
    let auth = "admin-secret";

    // Create skill
    let skill: Value = c
        .post(format!("{base}/workspace/skills"))
        .bearer_auth(auth)
        .json(&json!({"name": "review-pr", "description": "Checklist PR", "content": "# Review"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let skill_id = skill["id"].as_i64().unwrap();

    // Create prompt
    let prompt: Value = c
        .post(format!("{base}/workspace/prompts"))
        .bearer_auth(auth)
        .json(&json!({"label": "Ringkas", "text": "Ringkas thread ini"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let prompt_id = prompt["id"].as_i64().unwrap();

    // Create cron & toggle
    let cron: Value = c
        .post(format!("{base}/workspace/crons"))
        .bearer_auth(auth)
        .json(&json!({"name": "Digest pagi", "expr": "0 9 * * *", "prompt": "Rekap tugas hari ini"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let cron_id = cron["id"].as_i64().unwrap();
    assert_eq!(cron["enabled"], true);

    let toggled: Value = c
        .post(format!("{base}/workspace/crons/{cron_id}/toggle"))
        .bearer_auth(auth)
        .json(&json!({"enabled": false}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(toggled["enabled"], false);

    // Upsert account twice (same label updates existing row)
    let acc1: Value = c
        .post(format!("{base}/workspace/accounts"))
        .bearer_auth(auth)
        .json(&json!({"label": "Muse Utama", "quota_used": 25, "quota_limit": 100}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let acc_id = acc1["id"].as_i64().unwrap();

    let acc2: Value = c
        .post(format!("{base}/workspace/accounts"))
        .bearer_auth(auth)
        .json(&json!({"label": "Muse Utama", "quota_used": 60, "quota_limit": 100}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(acc2["id"].as_i64().unwrap(), acc_id);
    assert_eq!(acc2["quota_used"], 60);

    // Snapshot reflects all 4 collections
    let snap: Value = c
        .get(format!("{base}/workspace/snapshot"))
        .bearer_auth(auth)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(snap["skills"].as_array().unwrap().len(), 1);
    assert_eq!(snap["prompts"].as_array().unwrap().len(), 1);
    assert_eq!(snap["crons"].as_array().unwrap().len(), 1);
    assert_eq!(snap["crons"][0]["enabled"], false);
    assert_eq!(snap["accounts"].as_array().unwrap().len(), 1);
    assert_eq!(snap["accounts"][0]["quota_used"], 60);

    // Delete all records
    for path in [
        format!("/workspace/skills/{skill_id}"),
        format!("/workspace/prompts/{prompt_id}"),
        format!("/workspace/crons/{cron_id}"),
        format!("/workspace/accounts/{acc_id}"),
    ] {
        let res = c
            .delete(format!("{base}{path}"))
            .bearer_auth(auth)
            .send()
            .await
            .unwrap();
        assert_eq!(res.status().as_u16(), 200);
    }

    let snap2: Value = c
        .get(format!("{base}/workspace/snapshot"))
        .bearer_auth(auth)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(snap2["skills"].as_array().unwrap().len(), 0);
    assert_eq!(snap2["prompts"].as_array().unwrap().len(), 0);
    assert_eq!(snap2["crons"].as_array().unwrap().len(), 0);
    assert_eq!(snap2["accounts"].as_array().unwrap().len(), 0);

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn cron_expr_parser_matches_expected_utc_times() {
    // 2026-12-18 09:00:00 UTC is Friday (5)
    let ts: i64 = 1_797_584_400;
    let p = utc_parts(ts);
    assert_eq!((p.month, p.day, p.hour, p.minute, p.weekday), (12, 18, 9, 0, 5));

    assert!(matches_expr("* * * * *", ts).unwrap());
    assert!(matches_expr("0 9 * * *", ts).unwrap());
    assert!(matches_expr("*/15 9 * * 1-5", ts).unwrap());
    assert!(!matches_expr("5 9 * * *", ts).unwrap());
    assert!(!matches_expr("0 10 * * *", ts).unwrap());
    assert!(!matches_expr("0 9 * * 7", ts).unwrap()); // Sunday != Friday
    assert!(matches_expr("0 9 * * 5,7", ts).unwrap());
    assert!(matches_expr("bad expr", ts).is_err());
    assert!(matches_expr("*/0 * * * *", ts).is_err());
}

#[test]
fn cron_runner_executes_due_once_per_minute_and_skips_disabled() {
    let dir = temp_dir();
    std::fs::create_dir_all(dir.join("att")).unwrap();
    let cfg = Config {
        db_path: dir.join("hub.db"),
        attachments_dir: dir.join("att"),
        admin_token: "admin-secret".into(),
        supabase: None,
        max_attachment_bytes: 1024,
    };
    let conn = db::open_db(&cfg.db_path).unwrap();
    conn.execute(
        "INSERT INTO workspace_crons(name, expr, prompt, enabled, created_at) VALUES(?1, ?2, ?3, 1, 1)",
        rusqlite::params!["Pagi", "0 9 * * *", "Cek status tim"],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO workspace_crons(name, expr, prompt, enabled, created_at) VALUES(?1, ?2, ?3, 0, 1)",
        rusqlite::params!["Nonaktif", "0 9 * * *", "Jangan jalan"],
    )
    .unwrap();

    let (events, _) = broadcast::channel(16);
    let state = AppState {
        db: Arc::new(Mutex::new(conn)),
        cfg,
        events,
        mcp_sessions: mcp::new_session_store(),
        group_stops: ruang_noir_hub::group::StopRegistry::default(),
    };

    let ts: i64 = 1_797_584_400; // 2026-12-18 09:00:00 UTC
    assert_eq!(tick_due_crons(&state, ts), 1);
    // Same minute: must NOT fire twice
    assert_eq!(tick_due_crons(&state, ts + 30), 0);

    let db = state.db.lock().unwrap();
    let msg_count: i64 = db
        .query_row("SELECT COUNT(*) FROM messages WHERE room = 'tim'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(msg_count, 1);
    let body: String = db
        .query_row("SELECT body FROM messages LIMIT 1", [], |r| r.get(0))
        .unwrap();
    assert_eq!(body, "[cron: Pagi] Cek status tim");

    drop(db);
    let _ = std::fs::remove_dir_all(dir);
}
