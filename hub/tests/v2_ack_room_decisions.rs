use ruang_noir_hub::{build_app, Config};
use serde_json::{json, Value};
use std::path::PathBuf;

const ADMIN: &str = "admin-secret";
const AGENTS: [&str; 6] = ["noir", "rakit", "gaet", "kulik", "sebar", "rancang"];

fn rand_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

async fn spawn() -> (String, PathBuf) {
    let dir = std::env::temp_dir().join(format!("rn-v2-ack-{}", rand_suffix()));
    std::fs::create_dir_all(dir.join("att")).unwrap();
    let cfg = Config {
        db_path: dir.join("hub.db"),
        attachments_dir: dir.join("att"),
        admin_token: ADMIN.to_string(),
        supabase: None,
        max_attachment_bytes: 4096,
    };
    let app = build_app(cfg).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), dir)
}

async fn issue_agent_token(base: &str, agent: &str) -> String {
    let c = reqwest::Client::new();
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

async fn poll(c: &reqwest::Client, base: &str, token: &str, query: &str) -> Value {
    c.get(format!("{base}/agent/poll?{query}"))
        .bearer_auth(token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

/// Uji crash per agent: peek, "crash" (tanpa ack), pesan harus muncul lagi;
/// sesudah ack pesan hilang dan ack ulang idempoten. Ack id milik agent lain
/// tidak berpengaruh.
#[tokio::test]
async fn crash_without_ack_redelivers_for_every_agent() {
    let (base, _dir) = spawn().await;
    let c = reqwest::Client::new();
    let mut tokens = Vec::new();
    for agent in AGENTS {
        tokens.push((agent, issue_agent_token(&base, agent).await));
    }

    // Owner kirim satu pesan per agent di topik masing-masing.
    let mut sent_ids = Vec::new();
    for agent in AGENTS {
        let msg: Value = c
            .post(format!("{base}/messages"))
            .bearer_auth(ADMIN)
            .json(&json!({
                "body": format!("@{agent} tugas uji crash"),
                "room": format!("uji-{agent}"),
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(msg["room"], format!("uji-{agent}"));
        sent_ids.push(msg["id"].as_i64().unwrap());
    }

    for (i, (agent, token)) in tokens.iter().enumerate() {
        // Peek pertama: dapat pesan, lalu agent "crash" sebelum ack.
        let p1 = poll(&c, &base, token, "mode=peek").await;
        let msgs = p1["messages"].as_array().unwrap();
        assert_eq!(msgs.len(), 1, "{agent} peek pertama");
        assert_eq!(msgs[0]["id"].as_i64().unwrap(), sent_ids[i]);

        // Poll sesudah crash: pesan yang sama muncul lagi, tidak hilang.
        let p2 = poll(&c, &base, token, "mode=peek").await;
        assert_eq!(
            p2["messages"].as_array().unwrap().len(),
            1,
            "{agent} sesudah crash tanpa ack"
        );

        // Ack id milik agent lain tidak menandai apa pun.
        let other_id = sent_ids[(i + 1) % AGENTS.len()];
        let ack_foreign: Value = c
            .post(format!("{base}/agent/ack"))
            .bearer_auth(token)
            .json(&json!({"message_ids": [other_id]}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(ack_foreign["acked"], 0, "{agent} ack asing");

        // Ack sesudah selesai proses: pesan hilang dari poll.
        let ack: Value = c
            .post(format!("{base}/agent/ack"))
            .bearer_auth(token)
            .json(&json!({"message_ids": [sent_ids[i]]}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(ack["acked"], 1, "{agent} ack");
        let p3 = poll(&c, &base, token, "mode=peek").await;
        assert_eq!(p3["messages"].as_array().unwrap().len(), 0, "{agent} sesudah ack");

        // Ack ulang idempoten.
        let ack2: Value = c
            .post(format!("{base}/agent/ack"))
            .bearer_auth(token)
            .json(&json!({"message_ids": [sent_ids[i]]}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(ack2["acked"], 0, "{agent} ack ulang");
    }
}

/// Decisions dibaca sejak cursor: decision open lama tidak tenggelam walau
/// ada lebih dari 20 decision baru, dan yang resolved sesudah cursor ikut.
#[tokio::test]
async fn decisions_since_id_keeps_old_open_visible() {
    let (base, _dir) = spawn().await;
    let c = reqwest::Client::new();
    let t_rakit = issue_agent_token(&base, "rakit").await;

    // Decision open paling lama.
    let old: Value = c
        .post(format!("{base}/decisions"))
        .bearer_auth(&t_rakit)
        .json(&json!({"question": "keputusan lama masih open", "options": ["gas", "tahan"]}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let old_id = old["id"].as_i64().unwrap();

    // 25 decision lain yang langsung resolved, menenggelamkan LIMIT 20 lama.
    let mut last_id = old_id;
    for n in 0..25 {
        let d: Value = c
            .post(format!("{base}/decisions"))
            .bearer_auth(&t_rakit)
            .json(&json!({"question": format!("keputusan {n}"), "options": ["ya", "tidak"]}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        last_id = d["id"].as_i64().unwrap();
        let res = c
            .post(format!("{base}/decisions/{last_id}/choose"))
            .bearer_auth(ADMIN)
            .json(&json!({"choice": "ya"}))
            .send()
            .await
            .unwrap();
        assert!(res.status().is_success());
    }

    // Poll dari cursor 0: semua 26 ikut, urut naik, cursor maju ke id terakhir.
    let p = poll(&c, &base, &t_rakit, "mode=peek&decision_since_id=0").await;
    let decisions = p["decisions"].as_array().unwrap();
    assert_eq!(decisions.len(), 26);
    assert_eq!(decisions[0]["id"].as_i64().unwrap(), old_id);
    assert_eq!(p["next_decision_id"].as_i64().unwrap(), last_id);

    // Poll dari cursor terakhir: hanya decision open lama yang tetap ikut.
    let p2 = poll(
        &c,
        &base,
        &t_rakit,
        &format!("mode=peek&decision_since_id={last_id}"),
    )
    .await;
    let d2 = p2["decisions"].as_array().unwrap();
    assert_eq!(d2.len(), 1);
    assert_eq!(d2[0]["id"].as_i64().unwrap(), old_id);
    assert_eq!(d2[0]["status"], "open");
    assert_eq!(p2["next_decision_id"].as_i64().unwrap(), last_id);
}

/// Room/topik per proyek: kirim ke room, filter poll dan daftar pesan,
/// daftar room, dan room tidak valid ditolak.
#[tokio::test]
async fn rooms_filter_messages_and_poll() {
    let (base, _dir) = spawn().await;
    let c = reqwest::Client::new();
    let t_rakit = issue_agent_token(&base, "rakit").await;

    for (room, body) in [
        ("kantor-ai", "@rakit bahas kantor ai"),
        ("kenfa", "@rakit bahas kenfa"),
        ("tim", "@rakit bahas umum"),
    ] {
        let res = c
            .post(format!("{base}/messages"))
            .bearer_auth(ADMIN)
            .json(&json!({"body": body, "room": room}))
            .send()
            .await
            .unwrap();
        assert!(res.status().is_success());
    }

    // Tanpa room tetap 'tim'.
    let msg: Value = c
        .post(format!("{base}/messages"))
        .bearer_auth(ADMIN)
        .json(&json!({"body": "@rakit tanpa room"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(msg["room"], "tim");

    // Poll filter room hanya mengembalikan pesan room itu.
    let p = poll(&c, &base, &t_rakit, "mode=peek&room=kenfa").await;
    let msgs = p["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0]["room"], "kenfa");

    // Poll tanpa filter mengembalikan semua room.
    let p_all = poll(&c, &base, &t_rakit, "mode=peek").await;
    assert_eq!(p_all["messages"].as_array().unwrap().len(), 4);

    // Daftar pesan owner bisa difilter room.
    let list: Value = c
        .get(format!("{base}/messages?since_id=0&limit=100&room=kantor-ai"))
        .bearer_auth(ADMIN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(list["messages"].as_array().unwrap().len(), 1);

    // Daftar room memuat ketiga topik.
    let rooms: Value = c
        .get(format!("{base}/rooms"))
        .bearer_auth(&t_rakit)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let names: Vec<&str> = rooms["rooms"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r["room"].as_str())
        .collect();
    for expected in ["kantor-ai", "kenfa", "tim"] {
        assert!(names.contains(&expected), "room {expected} ada di {names:?}");
    }

    // Room tidak valid ditolak 400.
    let bad = c
        .post(format!("{base}/messages"))
        .bearer_auth(ADMIN)
        .json(&json!({"body": "@rakit halo", "room": "Room Jelek!"}))
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status().as_u16(), 400);
}
