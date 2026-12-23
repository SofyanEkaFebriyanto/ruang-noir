//! Approve keputusan dari shell NoirOS: agent dengan scope
//! decisions:approve exact boleh resolve, owner tetap boleh, agent lain
//! (termasuk Noir dengan wilayah "*") tetap ditolak.
use ruang_noir_hub::{build_app, Config};
use serde_json::{json, Value};
use std::path::PathBuf;

const ADMIN: &str = "admin-secret";

fn rand_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

async fn spawn() -> (String, PathBuf) {
    let dir = std::env::temp_dir().join(format!("rn-approve-shell-{}", rand_suffix()));
    std::fs::create_dir_all(dir.join("att")).unwrap();
    let cfg = Config {
        db_path: dir.join("hub.db"),
        attachments_dir: dir.join("att"),
        admin_token: ADMIN.into(),
        supabase: None,
        max_attachment_bytes: 4096,
    };
    let app = build_app(cfg).unwrap();
    // Agent khusus shell seperti di produksi: scopes kosong dulu.
    let conn = rusqlite::Connection::open(dir.join("hub.db")).unwrap();
    conn.execute(
        "INSERT INTO agents(agent_id, display_name, role, color, agent_type, scopes, task_prefix, poll_interval_minutes, is_active)
         VALUES('shell', 'NoirOS Shell', 'Shell', '#8b6cf0', 'agent', '[]', 'SH', 1, 1)",
        [],
    )
    .unwrap();
    drop(conn);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), dir)
}

async fn issue_token(c: &reqwest::Client, base: &str, agent: &str) -> String {
    let body: Value = c
        .post(format!("{base}/admin/agents/{agent}/token"))
        .bearer_auth(ADMIN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    body["token"].as_str().unwrap().to_string()
}

async fn set_scopes(
    c: &reqwest::Client,
    base: &str,
    token: &str,
    agent: &str,
    scopes: Value,
) -> reqwest::Response {
    c.post(format!("{base}/admin/agents/{agent}/scopes"))
        .bearer_auth(token)
        .json(&json!({"scopes": scopes}))
        .send()
        .await
        .unwrap()
}

async fn make_decision(c: &reqwest::Client, base: &str, token: &str, q: &str) -> i64 {
    let body: Value = c
        .post(format!("{base}/decisions"))
        .bearer_auth(token)
        .json(&json!({"question": q, "options": ["Setujui", "Tolak / Revisi"]}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    body["id"].as_i64().unwrap()
}

fn decision_row(dir: &PathBuf, id: i64) -> (String, Option<String>, Option<String>) {
    let conn = rusqlite::Connection::open(dir.join("hub.db")).unwrap();
    conn.query_row(
        "SELECT status, chosen, chosen_by FROM decisions WHERE id = ?1",
        rusqlite::params![id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .unwrap()
}

#[tokio::test]
async fn shell_with_scope_can_approve_and_reject_others_cannot() {
    let (base, dir) = spawn().await;
    let c = reqwest::Client::new();
    let t_shell = issue_token(&c, &base, "shell").await;
    let t_rakit = issue_token(&c, &base, "rakit").await;
    let t_noir = issue_token(&c, &base, "noir").await;

    let d1 = make_decision(&c, &base, &t_rakit, "approve dari shell?").await;
    let d2 = make_decision(&c, &base, &t_rakit, "tolak dari shell?").await;
    let d3 = make_decision(&c, &base, &t_rakit, "tetap terbuka").await;
    let d4 = make_decision(&c, &base, &t_rakit, "owner yang putuskan").await;

    // Sebelum scope diberikan shell ditolak, begitu juga agent lain dan
    // Noir yang wilayah tugasnya "*".
    for (nama, token) in [("shell", &t_shell), ("rakit", &t_rakit), ("noir", &t_noir)] {
        let res = c
            .post(format!("{base}/decisions/{d1}/resolve"))
            .bearer_auth(token)
            .json(&json!({"choice": "approve", "via": "noiros-shell"}))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 403, "{nama} tanpa scope harus ditolak");
    }
    assert_eq!(decision_row(&dir, d1).0, "open");

    // Admin memberi lima scope yang digas Sofyan.
    let res = set_scopes(
        &c,
        &base,
        ADMIN,
        "shell",
        json!(["hub:read", "chat:write", "tasks:read", "tasks:write", "decisions:approve"]),
    )
    .await;
    assert!(res.status().is_success(), "grant scopes: {}", res.status());

    // Shell approve d1 lewat bentuk resolve, tolak d2.
    let body: Value = c
        .post(format!("{base}/decisions/{d1}/resolve"))
        .bearer_auth(&t_shell)
        .json(&json!({"choice": "approve", "via": "noiros-shell"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(body["chosen"], "Setujui");
    assert_eq!(body["chosen_by"], "shell");
    assert_eq!(body["actor_kind"], "agent");

    let res = c
        .post(format!("{base}/decisions/{d2}/resolve"))
        .bearer_auth(&t_shell)
        .json(&json!({"choice": "reject", "via": "noiros-shell"}))
        .send()
        .await
        .unwrap();
    assert!(res.status().is_success());

    // Keputusan lain tidak ikut berubah, resolve ulang konflik.
    assert_eq!(decision_row(&dir, d1), ("resolved".into(), Some("Setujui".into()), Some("shell".into())));
    assert_eq!(decision_row(&dir, d2), ("resolved".into(), Some("Tolak / Revisi".into()), Some("shell".into())));
    assert_eq!(decision_row(&dir, d3).0, "open");
    let res = c
        .post(format!("{base}/decisions/{d1}/resolve"))
        .bearer_auth(&t_shell)
        .json(&json!({"choice": "reject"}))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 409, "resolve ulang harus konflik");

    // Pilihan resolve tidak valid ditolak sebelum menyentuh keputusan.
    let res = c
        .post(format!("{base}/decisions/{d3}/resolve"))
        .bearer_auth(&t_shell)
        .json(&json!({"choice": "gas"}))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 400);
    assert_eq!(decision_row(&dir, d3).0, "open");

    // Owner tetap bisa lewat choose lama, chosen_by sofyan.
    let body: Value = c
        .post(format!("{base}/decisions/{d4}/choose"))
        .bearer_auth(ADMIN)
        .json(&json!({"choice": "Setujui"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(body["chosen_by"], "sofyan");
    assert_eq!(body["actor_kind"], "owner");

    // Audit mencatat actor dan actor_kind per resolve.
    let conn = rusqlite::Connection::open(dir.join("hub.db")).unwrap();
    let mut stmt = conn
        .prepare(
            "SELECT actor_id, detail FROM audit_log
             WHERE action = 'decision.resolved' ORDER BY id",
        )
        .unwrap();
    let rows: Vec<(String, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].0, "shell");
    assert!(rows[0].1.contains("\"actor_kind\":\"agent\""), "{}", rows[0].1);
    assert_eq!(rows[2].0, "sofyan");
    assert!(rows[2].1.contains("\"actor_kind\":\"owner\""), "{}", rows[2].1);
}

#[tokio::test]
async fn shell_scope_grants_no_admin_and_can_be_revoked() {
    let (base, dir) = spawn().await;
    let c = reqwest::Client::new();
    let t_shell = issue_token(&c, &base, "shell").await;
    let res = set_scopes(&c, &base, ADMIN, "shell", json!(["decisions:approve"])).await;
    assert!(res.status().is_success());

    // Shell tidak bisa ubah scope, token, atau status agent siapa pun.
    for path in [
        "/admin/agents/shell/scopes",
        "/admin/agents/rakit/token",
        "/admin/agents/rakit/active",
    ] {
        let res = c
            .post(format!("{base}{path}"))
            .bearer_auth(&t_shell)
            .json(&json!({"scopes": ["decisions:approve"], "is_active": false}))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 403, "shell ke {path} harus ditolak");
    }

    // Scope tidak dikenal ditolak admin sekalipun, termasuk admin dan *.
    for scopes in [json!(["admin"]), json!(["*"]), json!(["decisions:approve", "hub:admin"])] {
        let res = set_scopes(&c, &base, ADMIN, "shell", scopes).await;
        assert_eq!(res.status(), 400);
    }

    // Wilayah tugas dipertahankan saat scope izin diatur dan dicabut.
    let res = set_scopes(&c, &base, ADMIN, "rakit", json!(["decisions:approve"])).await;
    assert!(res.status().is_success());
    let res = set_scopes(&c, &base, ADMIN, "rakit", json!([])).await;
    let body: Value = res.json().await.unwrap();
    let scopes: Vec<&str> = body["scopes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap())
        .collect();
    assert!(scopes.contains(&"coding"), "wilayah rakit hilang: {scopes:?}");
    assert!(!scopes.contains(&"decisions:approve"));

    // Cabut scope shell: resolve kembali ditolak.
    let d = make_decision(&c, &base, &t_shell, "sesudah cabut?").await;
    let res = set_scopes(&c, &base, ADMIN, "shell", json!([])).await;
    assert!(res.status().is_success());
    let res = c
        .post(format!("{base}/decisions/{d}/resolve"))
        .bearer_auth(&t_shell)
        .json(&json!({"choice": "approve"}))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 403);
    assert_eq!(decision_row(&dir, d).0, "open");
}
