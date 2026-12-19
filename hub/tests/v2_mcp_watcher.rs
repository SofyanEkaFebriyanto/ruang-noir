use ruang_noir_hub::{build_app, Config};
use serde_json::{json, Value};
use std::path::PathBuf;

fn rand_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

async fn spawn() -> (String, PathBuf) {
    let dir = std::env::temp_dir().join(format!("rn-v2-mcp-{}", rand_suffix()));
    std::fs::create_dir_all(dir.join("att")).unwrap();
    let cfg = Config {
        db_path: dir.join("hub.db"),
        attachments_dir: dir.join("att"),
        admin_token: "admin-secret".into(),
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
        .bearer_auth("admin-secret")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    body["token"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn agent_poll_peek_does_not_mark_read_while_consume_does() {
    let (base, _dir) = spawn().await;
    let c = reqwest::Client::new();
    let t_rakit = issue_agent_token(&base, "rakit").await;

    c.post(format!("{base}/messages"))
        .bearer_auth("admin-secret")
        .json(&json!({"body": "@rakit kerjakan PR #1"}))
        .send()
        .await
        .unwrap();

    // Peek 2x -> pesan tetap 'baru' dan tetap muncul
    let p1: Value = c
        .get(format!("{base}/agent/poll?mode=peek"))
        .bearer_auth(&t_rakit)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(p1["messages"].as_array().unwrap().len(), 1);

    let p2: Value = c
        .get(format!("{base}/agent/poll?mode=peek"))
        .bearer_auth(&t_rakit)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(p2["messages"].as_array().unwrap().len(), 1);

    // Consume -> dapat pesan sekali, lalu poll berikutnya kosong
    let c1: Value = c
        .get(format!("{base}/agent/poll?mode=consume"))
        .bearer_auth(&t_rakit)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(c1["messages"].as_array().unwrap().len(), 1);

    let p3: Value = c
        .get(format!("{base}/agent/poll?mode=peek"))
        .bearer_auth(&t_rakit)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(p3["messages"].as_array().unwrap().len(), 0);
}

async fn mcp_call(
    c: &reqwest::Client,
    base: &str,
    token: &str,
    session_id: Option<&str>,
    body: Value,
) -> reqwest::Response {
    let mut req = c
        .post(format!("{base}/mcp"))
        .bearer_auth(token)
        .header("Accept", "application/json, text/event-stream")
        .json(&body);
    if let Some(sid) = session_id {
        req = req.header("Mcp-Session-Id", sid);
    }
    req.send().await.unwrap()
}

async fn mcp_init(c: &reqwest::Client, base: &str, token: &str) -> String {
    let r = mcp_call(
        c,
        base,
        token,
        None,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": {"name": "muse-test", "version": "1.0"}
            }
        }),
    )
    .await;
    assert_eq!(r.status(), 200);
    let sid = r
        .headers()
        .get("mcp-session-id")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let n = mcp_call(
        c,
        base,
        token,
        Some(&sid),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
    )
    .await;
    assert_eq!(n.status(), 202);
    sid
}

async fn mcp_tool(
    c: &reqwest::Client,
    base: &str,
    token: &str,
    sid: &str,
    id: i64,
    name: &str,
    args: Value,
) -> Value {
    mcp_call(
        c,
        base,
        token,
        Some(sid),
        json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": args}}),
    )
    .await
    .json()
    .await
    .unwrap()
}

fn tool_text<'a>(v: &'a Value) -> &'a str {
    v["result"]["content"][0]["text"].as_str().unwrap()
}

fn tool_payload(v: &Value) -> Value {
    serde_json::from_str(tool_text(v)).unwrap()
}

#[tokio::test]
async fn mcp_streamable_http_end_to_end_and_isolation() {
    let (base, _dir) = spawn().await;
    let c = reqwest::Client::new();
    let t_noir = issue_agent_token(&base, "noir").await;
    let t_rakit = issue_agent_token(&base, "rakit").await;
    let t_kulik = issue_agent_token(&base, "kulik").await;

    // 1. Auth & session enforcement
    let r = mcp_call(&c, &base, "salah", None, json!({"jsonrpc":"2.0","id":1,"method":"initialize"})).await;
    assert_eq!(r.status(), 401);
    let r = mcp_call(&c, &base, "admin-secret", None, json!({"jsonrpc":"2.0","id":1,"method":"initialize"})).await;
    assert_eq!(r.status(), 403);
    let r = mcp_call(&c, &base, &t_noir, None, json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})).await;
    assert_eq!(r.status(), 400);

    // 2. Initialize & tools/list (8 tools)
    let sid_noir = mcp_init(&c, &base, &t_noir).await;
    let sid_rakit = mcp_init(&c, &base, &t_rakit).await;
    let sid_kulik = mcp_init(&c, &base, &t_kulik).await;

    // Session milik noir tidak bisa dipakai dengan token rakit
    let hijack = mcp_call(
        &c,
        &base,
        &t_rakit,
        Some(&sid_noir),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
    )
    .await;
    assert_eq!(hijack.status(), 400);

    let list_res: Value = mcp_call(
        &c,
        &base,
        &t_noir,
        Some(&sid_noir),
        json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list"}),
    )
    .await
    .json()
    .await
    .unwrap();
    let tools = list_res["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 16);
    let mut names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        vec![
            "ack_pesan",
            "ambil_pesan_baru",
            "ambil_tugas",
            "ambil_workspace",
            "buat_cron",
            "buat_keputusan",
            "buat_tugas",
            "daftar_agen",
            "daftar_keputusan",
            "daftar_topik",
            "daftar_tugas",
            "kirim_pesan",
            "siapa_saya",
            "simpan_prompt",
            "simpan_skill",
            "update_tugas",
        ]
    );

    // 3. siapa_saya & daftar_agen (tidak pernah bocor token_hash)
    let me_res: Value = mcp_call(
        &c,
        &base,
        &t_rakit,
        Some(&sid_rakit),
        json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "siapa_saya", "arguments": {}}}),
    )
    .await
    .json()
    .await
    .unwrap();
    assert!(me_res["result"]["content"][0]["text"].as_str().unwrap().contains("rakit"));

    // Identitas selalu dari token, tidak pernah dari body arguments
    let spoof: Value = mcp_call(
        &c,
        &base,
        &t_rakit,
        Some(&sid_rakit),
        json!({"jsonrpc": "2.0", "id": 40, "method": "tools/call", "params": {"name": "siapa_saya", "arguments": {"agent_id": "noir", "agent": "noir"}}}),
    )
    .await
    .json()
    .await
    .unwrap();
    let spoof_payload: Value = serde_json::from_str(spoof["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(spoof_payload["agent_id"], "rakit");

    let agen_res: Value = mcp_call(
        &c,
        &base,
        &t_rakit,
        Some(&sid_rakit),
        json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "daftar_agen", "arguments": {}}}),
    )
    .await
    .json()
    .await
    .unwrap();
    let agen_text = agen_res["result"]["content"][0]["text"].as_str().unwrap();
    assert!(!agen_text.contains("token_hash"));
    assert!(agen_text.contains("rancang"));
    assert!(!agen_text.contains(&t_rakit));
    let agen_payload: Value = serde_json::from_str(agen_text).unwrap();
    assert!(agen_payload["agents"].as_array().unwrap().iter().all(|a| a.get("token_hash").is_none()));

    // 4. Hybrid flow: pesan -> peek -> ambil_pesan_baru -> peek kosong
    c.post(format!("{base}/messages"))
        .bearer_auth("admin-secret")
        .json(&json!({"body": "@rakit tolong buat endpoint baru"}))
        .send()
        .await
        .unwrap();
    let peek: Value = c
        .get(format!("{base}/agent/poll?mode=peek"))
        .bearer_auth(&t_rakit)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(peek["messages"].as_array().unwrap().len(), 1);

    let ambil_rakit: Value = mcp_call(
        &c,
        &base,
        &t_rakit,
        Some(&sid_rakit),
        json!({"jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": {"name": "ambil_pesan_baru", "arguments": {}}}),
    )
    .await
    .json()
    .await
    .unwrap();
    assert!(ambil_rakit["result"]["content"][0]["text"].as_str().unwrap().contains("endpoint baru"));

    // ambil_pesan_baru bersifat consume: peek berikutnya kosong
    let peek_empty: Value = c
        .get(format!("{base}/agent/poll?mode=peek"))
        .bearer_auth(&t_rakit)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(peek_empty["messages"].as_array().unwrap().len(), 0);

    // Kulik tidak menerima pesan milik rakit
    let ambil_kulik: Value = mcp_call(
        &c,
        &base,
        &t_kulik,
        Some(&sid_kulik),
        json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": "ambil_pesan_baru", "arguments": {}}}),
    )
    .await
    .json()
    .await
    .unwrap();
    let kulik_payload: Value = serde_json::from_str(
        ambil_kulik["result"]["content"][0]["text"].as_str().unwrap(),
    )
    .unwrap();
    assert_eq!(kulik_payload["messages"].as_array().unwrap().len(), 0);

    // 5. Tugas lewat MCP: buat_tugas -> ambil_tugas (race) -> update_tugas -> menunggu_persetujuan -> Owner approve
    let mk_bad: Value = mcp_call(
        &c,
        &base,
        &t_noir,
        Some(&sid_noir),
        json!({"jsonrpc": "2.0", "id": 8, "method": "tools/call", "params": {
            "name": "buat_tugas",
            "arguments": {"untuk": "rakit", "judul": "Poster", "detail": "IG", "wilayah": "desain"}
        }}),
    )
    .await
    .json()
    .await
    .unwrap();
    assert_eq!(mk_bad["result"]["isError"], true);
    assert!(mk_bad["result"]["content"][0]["text"].as_str().unwrap().contains("di luar scope"));

    // Penolakan out-of-scope tercatat di audit_log (actor = noir dari token)
    let audit: Value = c
        .get(format!("{base}/audit?actor=noir&limit=50"))
        .bearer_auth("admin-secret")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(audit["audit"]
        .as_array()
        .unwrap()
        .iter()
        .any(|l| l["action"] == "task.scope_rejected" && l["target_id"] == "rakit"));

    let mk_ok: Value = mcp_call(
        &c,
        &base,
        &t_noir,
        Some(&sid_noir),
        json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": {
            "name": "buat_tugas",
            "arguments": {"untuk": "rakit", "judul": "API baru", "detail": "Endpoint /mcp", "wilayah": "coding"}
        }}),
    )
    .await
    .json()
    .await
    .unwrap();
    assert_ne!(mk_ok["result"]["isError"], true);
    let created: Value = serde_json::from_str(mk_ok["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let code = created["code"].as_str().unwrap().to_string();

    // Concurrent claim race: 2 calls ambil_tugas -> tepat 1 sukses, 1 gagal
    let c1 = mcp_call(
        &c, &base, &t_rakit, Some(&sid_rakit),
        json!({"jsonrpc": "2.0", "id": 10, "method": "tools/call", "params": {"name": "ambil_tugas", "arguments": {"id": code}}}),
    );
    let c2 = mcp_call(
        &c, &base, &t_rakit, Some(&sid_rakit),
        json!({"jsonrpc": "2.0", "id": 11, "method": "tools/call", "params": {"name": "ambil_tugas", "arguments": {"id": code}}}),
    );
    let (r1, r2) = tokio::join!(c1, c2);
    let v1: Value = r1.json().await.unwrap();
    let v2: Value = r2.json().await.unwrap();
    let err_count = [v1["result"]["isError"].as_bool().unwrap_or(false), v2["result"]["isError"].as_bool().unwrap_or(false)]
        .into_iter()
        .filter(|e| *e)
        .count();
    assert_eq!(err_count, 1);
    let mut winner_status = String::new();
    for v in [&v1, &v2] {
        if !v["result"]["isError"].as_bool().unwrap_or(false) {
            let p: Value = serde_json::from_str(v["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
            winner_status = p["status"].as_str().unwrap().to_string();
        }
    }
    assert_eq!(winner_status, "diambil");

    // Tidak boleh loncat langsung ke selesai
    let skip_done: Value = mcp_call(
        &c, &base, &t_rakit, Some(&sid_rakit),
        json!({"jsonrpc": "2.0", "id": 12, "method": "tools/call", "params": {"name": "update_tugas", "arguments": {"id": code, "status": "selesai"}}}),
    )
    .await
    .json()
    .await
    .unwrap();
    assert_eq!(skip_done["result"]["isError"], true);
    assert!(skip_done["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("tidak diizinkan memindahkan tugas ke selesai"));

    // ditolak/terblokir wajib alasan (kosong maupun hanya spasi ditolak)
    for (idx, args) in [
        (120, json!({"id": code, "status": "terblokir"})),
        (121, json!({"id": code, "status": "ditolak"})),
        (122, json!({"id": code, "status": "terblokir", "alasan": "   "})),
    ] {
        let no_reason: Value = mcp_call(
            &c, &base, &t_rakit, Some(&sid_rakit),
            json!({"jsonrpc": "2.0", "id": idx, "method": "tools/call", "params": {"name": "update_tugas", "arguments": args}}),
        )
        .await
        .json()
        .await
        .unwrap();
        assert_eq!(no_reason["result"]["isError"], true);
        assert!(no_reason["result"]["content"][0]["text"].as_str().unwrap().contains("alasan wajib"));
    }

    // Agent lain tidak boleh claim atau update tugas milik rakit
    let foreign_claim: Value = mcp_call(
        &c, &base, &t_kulik, Some(&sid_kulik),
        json!({"jsonrpc": "2.0", "id": 13, "method": "tools/call", "params": {"name": "ambil_tugas", "arguments": {"id": code}}}),
    )
    .await
    .json()
    .await
    .unwrap();
    assert_eq!(foreign_claim["result"]["isError"], true);
    assert!(foreign_claim["result"]["content"][0]["text"].as_str().unwrap().contains("bukan untuk agent"));

    let foreign_update: Value = mcp_call(
        &c, &base, &t_kulik, Some(&sid_kulik),
        json!({"jsonrpc": "2.0", "id": 14, "method": "tools/call", "params": {"name": "update_tugas", "arguments": {"id": code, "status": "dikerjakan"}}}),
    )
    .await
    .json()
    .await
    .unwrap();
    assert_eq!(foreign_update["result"]["isError"], true);
    assert!(foreign_update["result"]["content"][0]["text"].as_str().unwrap().contains("bukan milik agent"));

    // Geser diambil -> dikerjakan -> menunggu_persetujuan -> Owner pilih decision
    mcp_call(
        &c, &base, &t_rakit, Some(&sid_rakit),
        json!({"jsonrpc": "2.0", "id": 15, "method": "tools/call", "params": {"name": "update_tugas", "arguments": {"id": code, "status": "dikerjakan"}}}),
    ).await;
    let wait_res: Value = mcp_call(
        &c, &base, &t_rakit, Some(&sid_rakit),
        json!({"jsonrpc": "2.0", "id": 16, "method": "tools/call", "params": {
            "name": "update_tugas",
            "arguments": {"id": code, "status": "menunggu_persetujuan", "hasil": "PR #99"}
        }}),
    ).await.json().await.unwrap();
    let updated_task: Value = serde_json::from_str(wait_res["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(updated_task["status"], "menunggu_persetujuan");
    let did = updated_task["approval_decision_id"].as_i64().unwrap();

    // Owner klik Setujui di kartu decision tertaut -> task jadi selesai
    let ch = c
        .post(format!("{base}/decisions/{did}/choose"))
        .bearer_auth("admin-secret")
        .json(&json!({"choice": "Setujui"}))
        .send()
        .await
        .unwrap();
    assert_eq!(ch.status(), 200);

    // Decision tertaut ter-resolve oleh finalize linked-decision
    let poll_after: Value = c
        .get(format!("{base}/agent/poll"))
        .bearer_auth(&t_rakit)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(poll_after["decisions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["id"] == did && d["status"] == "resolved" && d["chosen"] == "Setujui"));

    // Cek daftar_tugas menunjukkan status selesai
    let list_tasks: Value = mcp_call(
        &c, &base, &t_rakit, Some(&sid_rakit),
        json!({"jsonrpc": "2.0", "id": 17, "method": "tools/call", "params": {"name": "daftar_tugas", "arguments": {"status": "selesai"}}}),
    ).await.json().await.unwrap();
    assert!(list_tasks["result"]["content"][0]["text"].as_str().unwrap().contains(&code));

    // kirim_pesan ke owner tampil di GET /messages Owner
    mcp_call(
        &c, &base, &t_rakit, Some(&sid_rakit),
        json!({"jsonrpc": "2.0", "id": 18, "method": "tools/call", "params": {"name": "kirim_pesan", "arguments": {"ke": "owner", "isi": "Sudah beres Bos"}}}),
    ).await;
    let owner_msgs: Value = c
        .get(format!("{base}/messages?since_id=0"))
        .bearer_auth("admin-secret")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(owner_msgs["messages"].as_array().unwrap().iter().any(|m| m["body"] == "Sudah beres Bos"));

    // GET /mcp tanpa token valid ditolak, token owner dilarang di /mcp
    let sse_bad = c
        .get(format!("{base}/mcp"))
        .bearer_auth("salah")
        .header("Mcp-Session-Id", &sid_rakit)
        .send()
        .await
        .unwrap();
    assert_eq!(sse_bad.status(), 401);
    let del_owner = c
        .delete(format!("{base}/mcp"))
        .bearer_auth("admin-secret")
        .header("Mcp-Session-Id", &sid_rakit)
        .send()
        .await
        .unwrap();
    assert_eq!(del_owner.status(), 403);

    // GET /mcp SSE + DELETE /mcp
    let sse_res = c
        .get(format!("{base}/mcp"))
        .bearer_auth(&t_rakit)
        .header("Mcp-Session-Id", &sid_rakit)
        .send()
        .await
        .unwrap();
    assert_eq!(sse_res.status(), 200);
    assert!(sse_res.headers().get("content-type").unwrap().to_str().unwrap().contains("text/event-stream"));
    drop(sse_res);

    let del_res = c
        .delete(format!("{base}/mcp"))
        .bearer_auth(&t_rakit)
        .header("Mcp-Session-Id", &sid_rakit)
        .send()
        .await
        .unwrap();
    assert_eq!(del_res.status(), 204);

    // Sesi yang dihapus tidak valid lagi (400)
    let after_del = mcp_call(
        &c, &base, &t_rakit, Some(&sid_rakit),
        json!({"jsonrpc": "2.0", "id": 19, "method": "tools/list"}),
    ).await;
    assert_eq!(after_del.status(), 400);
}

#[tokio::test]
async fn mcp_task_reason_paths_owner_reject_and_direct_approve() {
    let (base, _dir) = spawn().await;
    let c = reqwest::Client::new();
    let t_noir = issue_agent_token(&base, "noir").await;
    let t_rakit = issue_agent_token(&base, "rakit").await;
    let t_kulik = issue_agent_token(&base, "kulik").await;
    let sid_noir = mcp_init(&c, &base, &t_noir).await;
    let sid_rakit = mcp_init(&c, &base, &t_rakit).await;
    let sid_kulik = mcp_init(&c, &base, &t_kulik).await;

    // buat_tugas scoped -> RK-001
    let mk = mcp_tool(
        &c, &base, &t_noir, &sid_noir, 1, "buat_tugas",
        json!({"untuk": "rakit", "judul": "Jalur alasan", "detail": "Uji alasan wajib", "wilayah": "coding"}),
    )
    .await;
    assert_ne!(mk["result"]["isError"], true);
    assert_eq!(tool_payload(&mk)["code"], "RK-001");

    // Kulik tidak boleh claim tugas rakit; rakit claim sukses lalu claim kedua conflict
    let foreign = mcp_tool(&c, &base, &t_kulik, &sid_kulik, 2, "ambil_tugas", json!({"id": "RK-001"})).await;
    assert_eq!(foreign["result"]["isError"], true);
    assert!(tool_text(&foreign).contains("bukan untuk agent"));

    let claim = mcp_tool(&c, &base, &t_rakit, &sid_rakit, 3, "ambil_tugas", json!({"id": "RK-001"})).await;
    assert_ne!(claim["result"]["isError"], true);
    assert_eq!(tool_payload(&claim)["status"], "diambil");

    let claim_again = mcp_tool(&c, &base, &t_rakit, &sid_rakit, 4, "ambil_tugas", json!({"id": "RK-001"})).await;
    assert_eq!(claim_again["result"]["isError"], true);
    assert!(tool_text(&claim_again).contains("sudah diambil"));

    // terblokir/ditolak tanpa alasan -> error; dengan alasan -> berhasil
    let no_alasan = mcp_tool(
        &c, &base, &t_rakit, &sid_rakit, 5, "update_tugas",
        json!({"id": "RK-001", "status": "terblokir"}),
    )
    .await;
    assert_eq!(no_alasan["result"]["isError"], true);
    assert!(tool_text(&no_alasan).contains("alasan wajib"));

    let empty_alasan = mcp_tool(
        &c, &base, &t_rakit, &sid_rakit, 6, "update_tugas",
        json!({"id": "RK-001", "status": "ditolak", "alasan": ""}),
    )
    .await;
    assert_eq!(empty_alasan["result"]["isError"], true);
    assert!(tool_text(&empty_alasan).contains("alasan wajib"));

    let blocked = mcp_tool(
        &c, &base, &t_rakit, &sid_rakit, 7, "update_tugas",
        json!({"id": "RK-001", "status": "terblokir", "alasan": "menunggu akses repo"}),
    )
    .await;
    assert_ne!(blocked["result"]["isError"], true);
    assert_eq!(tool_payload(&blocked)["status"], "terblokir");
    assert_eq!(tool_payload(&blocked)["reason"], "menunggu akses repo");

    // Agent tetap tidak boleh pindah ke selesai dari terblokir
    let skip = mcp_tool(
        &c, &base, &t_rakit, &sid_rakit, 8, "update_tugas",
        json!({"id": "RK-001", "status": "selesai"}),
    )
    .await;
    assert_eq!(skip["result"]["isError"], true);
    assert!(tool_text(&skip).contains("tidak diizinkan memindahkan tugas ke selesai"));

    // terblokir -> dikerjakan -> menunggu_persetujuan (decision bridge terbentuk)
    let working = mcp_tool(
        &c, &base, &t_rakit, &sid_rakit, 9, "update_tugas",
        json!({"id": "RK-001", "status": "dikerjakan"}),
    )
    .await;
    assert_ne!(working["result"]["isError"], true);
    assert_eq!(tool_payload(&working)["status"], "dikerjakan");

    let waiting = mcp_tool(
        &c, &base, &t_rakit, &sid_rakit, 10, "update_tugas",
        json!({"id": "RK-001", "status": "menunggu_persetujuan", "hasil": "PR #100"}),
    )
    .await;
    assert_ne!(waiting["result"]["isError"], true);
    let waiting_payload = tool_payload(&waiting);
    assert_eq!(waiting_payload["status"], "menunggu_persetujuan");
    let did_reject = waiting_payload["approval_decision_id"].as_i64().unwrap();

    // Owner reject tanpa alasan -> 400; dengan alasan -> ditolak & decision resolved
    let reject_empty = c
        .post(format!("{base}/tasks/RK-001/reject"))
        .bearer_auth("admin-secret")
        .json(&json!({"reason": ""}))
        .send()
        .await
        .unwrap();
    assert_eq!(reject_empty.status(), 400);

    let rejected: Value = c
        .post(format!("{base}/tasks/RK-001/reject"))
        .bearer_auth("admin-secret")
        .json(&json!({"reason": "masih perlu revisi"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(rejected["status"], "ditolak");
    assert_eq!(rejected["reason"], "masih perlu revisi");

    let poll_after_reject: Value = c
        .get(format!("{base}/agent/poll?mode=peek"))
        .bearer_auth(&t_rakit)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(poll_after_reject["decisions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["id"] == did_reject && d["status"] == "resolved" && d["chosen"] == "Tolak / Revisi"));

    // Jalur approve langsung Owner (bukan lewat kartu decision)
    let mk2 = mcp_tool(
        &c, &base, &t_noir, &sid_noir, 11, "buat_tugas",
        json!({"untuk": "rakit", "judul": "Jalur approve", "detail": "Approve langsung", "wilayah": "deploy"}),
    )
    .await;
    assert_eq!(tool_payload(&mk2)["code"], "RK-002");

    let claim2 = mcp_tool(&c, &base, &t_rakit, &sid_rakit, 12, "ambil_tugas", json!({"id": "RK-002"})).await;
    assert_ne!(claim2["result"]["isError"], true);
    let working2 = mcp_tool(
        &c, &base, &t_rakit, &sid_rakit, 13, "update_tugas",
        json!({"id": "RK-002", "status": "dikerjakan"}),
    )
    .await;
    assert_ne!(working2["result"]["isError"], true);
    let waiting2 = mcp_tool(
        &c, &base, &t_rakit, &sid_rakit, 14, "update_tugas",
        json!({"id": "RK-002", "status": "menunggu_persetujuan", "hasil": "PR #101"}),
    )
    .await;
    let did_approve = tool_payload(&waiting2)["approval_decision_id"].as_i64().unwrap();

    // Agent tidak boleh approve; Owner approve -> selesai & decision resolved
    let agent_approve = c
        .post(format!("{base}/tasks/RK-002/approve"))
        .bearer_auth(&t_kulik)
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(agent_approve.status(), 403);

    let approved: Value = c
        .post(format!("{base}/tasks/RK-002/approve"))
        .bearer_auth("admin-secret")
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(approved["status"], "selesai");

    let poll_after_approve: Value = c
        .get(format!("{base}/agent/poll?mode=peek"))
        .bearer_auth(&t_rakit)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(poll_after_approve["decisions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["id"] == did_approve && d["status"] == "resolved" && d["chosen"] == "Setujui"));

    // daftar_tugas hanya_milik_saya memfilter per status
    let mine_rejected = mcp_tool(
        &c, &base, &t_rakit, &sid_rakit, 15, "daftar_tugas",
        json!({"status": "ditolak", "hanya_milik_saya": true}),
    )
    .await;
    assert!(tool_text(&mine_rejected).contains("RK-001"));
    let mine_done = mcp_tool(
        &c, &base, &t_rakit, &sid_rakit, 16, "daftar_tugas",
        json!({"status": "selesai", "hanya_milik_saya": true}),
    )
    .await;
    assert!(tool_text(&mine_done).contains("RK-002"));
}

#[tokio::test]
async fn mcp_session_invalidated_on_token_rotation_and_deactivation() {
    let (base, _dir) = spawn().await;
    let c = reqwest::Client::new();
    let t_noir = issue_agent_token(&base, "noir").await;
    let t_kulik_1 = issue_agent_token(&base, "kulik").await;
    let sid_noir = mcp_init(&c, &base, &t_noir).await;
    let sid_kulik = mcp_init(&c, &base, &t_kulik_1).await;

    let ok = mcp_call(
        &c, &base, &t_kulik_1, Some(&sid_kulik),
        json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
    )
    .await;
    assert_eq!(ok.status(), 200);

    // Rotasi token kulik -> sesi lama kulik invalid meski token baru valid untuk agent sama
    let t_kulik_2 = issue_agent_token(&base, "kulik").await;
    assert_ne!(t_kulik_1, t_kulik_2);
    let after_rotate = mcp_call(
        &c, &base, &t_kulik_2, Some(&sid_kulik),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
    )
    .await;
    assert_eq!(after_rotate.status(), 400);
    let old_token = mcp_call(
        &c, &base, &t_kulik_1, Some(&sid_kulik),
        json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list"}),
    )
    .await;
    assert_eq!(old_token.status(), 401);

    // Sesi noir tidak terdampak rotasi kulik
    let noir_ok = mcp_call(
        &c, &base, &t_noir, Some(&sid_noir),
        json!({"jsonrpc": "2.0", "id": 4, "method": "tools/list"}),
    )
    .await;
    assert_eq!(noir_ok.status(), 200);

    // Sesi baru dengan token hasil rotasi berjalan normal
    let sid_kulik_2 = mcp_init(&c, &base, &t_kulik_2).await;

    // Nonaktifkan kulik -> token ditolak; aktifkan lagi -> token valid lagi tapi sesi lama tetap invalid
    let deact = c
        .post(format!("{base}/admin/agents/kulik/active"))
        .bearer_auth("admin-secret")
        .json(&json!({"is_active": false}))
        .send()
        .await
        .unwrap();
    assert_eq!(deact.status(), 200);
    let while_inactive = mcp_call(
        &c, &base, &t_kulik_2, Some(&sid_kulik_2),
        json!({"jsonrpc": "2.0", "id": 5, "method": "tools/list"}),
    )
    .await;
    assert_eq!(while_inactive.status(), 401);

    let react = c
        .post(format!("{base}/admin/agents/kulik/active"))
        .bearer_auth("admin-secret")
        .json(&json!({"is_active": true}))
        .send()
        .await
        .unwrap();
    assert_eq!(react.status(), 200);
    let after_react = mcp_call(
        &c, &base, &t_kulik_2, Some(&sid_kulik_2),
        json!({"jsonrpc": "2.0", "id": 6, "method": "tools/list"}),
    )
    .await;
    assert_eq!(after_react.status(), 400);

    let noir_still_ok = mcp_call(
        &c, &base, &t_noir, Some(&sid_noir),
        json!({"jsonrpc": "2.0", "id": 7, "method": "tools/list"}),
    )
    .await;
    assert_eq!(noir_still_ok.status(), 200);
}

#[tokio::test]
async fn linked_decision_rejects_noncanonical_choice_without_resolving() {
    let (base, _dir) = spawn().await;
    let c = reqwest::Client::new();
    let t_noir = issue_agent_token(&base, "noir").await;
    let t_rakit = issue_agent_token(&base, "rakit").await;
    let sid_noir = mcp_init(&c, &base, &t_noir).await;
    let sid_rakit = mcp_init(&c, &base, &t_rakit).await;

    // Alur tugas sampai menunggu_persetujuan sehingga decision tertaut terbentuk
    let mk = mcp_tool(
        &c, &base, &t_noir, &sid_noir, 1, "buat_tugas",
        json!({"untuk": "rakit", "judul": "Keputusan tertaut", "detail": "Uji pilihan kanonis", "wilayah": "coding"}),
    )
    .await;
    assert_ne!(mk["result"]["isError"], true);
    let code = tool_payload(&mk)["code"].as_str().unwrap().to_string();
    assert_eq!(code, "RK-001");

    let claim = mcp_tool(&c, &base, &t_rakit, &sid_rakit, 2, "ambil_tugas", json!({"id": code})).await;
    assert_eq!(tool_payload(&claim)["status"], "diambil");

    let working = mcp_tool(
        &c, &base, &t_rakit, &sid_rakit, 3, "update_tugas",
        json!({"id": code, "status": "dikerjakan"}),
    )
    .await;
    assert_eq!(tool_payload(&working)["status"], "dikerjakan");

    let waiting = mcp_tool(
        &c, &base, &t_rakit, &sid_rakit, 4, "update_tugas",
        json!({"id": code, "status": "menunggu_persetujuan", "hasil": "PR final-fix"}),
    )
    .await;
    let waiting_payload = tool_payload(&waiting);
    assert_eq!(waiting_payload["status"], "menunggu_persetujuan");
    let did = waiting_payload["approval_decision_id"].as_i64().unwrap();

    // Pilihan non-kanonis (huruf kecil) pada decision tertaut -> 400 sebelum resolve
    let bad = c
        .post(format!("{base}/decisions/{did}/choose"))
        .bearer_auth("admin-secret")
        .json(&json!({"choice": "setujui"}))
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), 400);

    // Decision masih open dan belum ada pilihan tersimpan
    let poll: Value = c
        .get(format!("{base}/agent/poll?mode=peek"))
        .bearer_auth(&t_rakit)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let open_decision = poll["decisions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == did)
        .unwrap();
    assert_eq!(open_decision["status"], "open");
    assert!(open_decision["chosen"].is_null());

    // Tugas masih menunggu_persetujuan
    let waiting_tasks: Value = c
        .get(format!("{base}/tasks?status=menunggu_persetujuan&assignee=rakit"))
        .bearer_auth("admin-secret")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(waiting_tasks["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["code"] == code && t["status"] == "menunggu_persetujuan"));

    // Pilihan kanonis persis "Setujui" tetap diterima dan menyelesaikan tugas
    let ok = c
        .post(format!("{base}/decisions/{did}/choose"))
        .bearer_auth("admin-secret")
        .json(&json!({"choice": "Setujui"}))
        .send()
        .await
        .unwrap();
    assert_eq!(ok.status(), 200);

    let done_tasks: Value = c
        .get(format!("{base}/tasks?status=selesai&assignee=rakit"))
        .bearer_auth("admin-secret")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(done_tasks["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["code"] == code && t["status"] == "selesai"));

    let poll_after: Value = c
        .get(format!("{base}/agent/poll?mode=peek"))
        .bearer_auth(&t_rakit)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(poll_after["decisions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["id"] == did && d["status"] == "resolved" && d["chosen"] == "Setujui"));
}
