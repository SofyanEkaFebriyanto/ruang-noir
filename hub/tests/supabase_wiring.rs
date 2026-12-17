use axum::{extract::Path, http::HeaderMap, routing::post, Json, Router};
use ruang_noir_hub::supabase::SupabaseConfig;
use ruang_noir_hub::{build_app, Config};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const ADMIN: &str = "admin-secret";

type Store = Arc<Mutex<HashMap<String, Vec<u8>>>>;

/// Mock Supabase Storage: catat header auth, simpan objek di memori.
async fn spawn_mock() -> (String, Store, Arc<Mutex<Vec<String>>>) {
    let store: Store = Arc::new(Mutex::new(HashMap::new()));
    let seen_auth: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let s1 = store.clone();
    let a1 = seen_auth.clone();
    let s2 = store.clone();
    let app = Router::new()
        .route(
            "/storage/v1/object/lampiran/{*path}",
            post(move |Path(path): Path<String>, headers: HeaderMap, body: axum::body::Bytes| {
                let s = s1.clone();
                let a = a1.clone();
                async move {
                    a.lock().unwrap().push(
                        headers
                            .get("authorization")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("")
                            .to_string(),
                    );
                    assert_eq!(headers.get("x-upsert").unwrap(), "false");
                    s.lock().unwrap().insert(path, body.to_vec());
                    Json(json!({"Key": "ok"}))
                }
            })
            .get(move |Path(path): Path<String>| {
                let s = s2.clone();
                async move { s.lock().unwrap().get(&path).cloned().unwrap_or_default() }
            }),
        )
        .route(
            "/storage/v1/object/sign/lampiran/{*path}",
            post(|Path(path): Path<String>| async move {
                Json(json!({"signedURL": format!("/object/sign/lampiran/{path}?token=uji")}))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), store, seen_auth)
}

#[tokio::test]
async fn lampiran_naik_turun_lewat_supabase() {
    let (mock_url, store, seen_auth) = spawn_mock().await;
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "rn-supabase-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(dir.join("att")).unwrap();
    let cfg = Config {
        db_path: dir.join("hub.db"),
        attachments_dir: dir.join("att"),
        admin_token: ADMIN.into(),
        supabase: Some(SupabaseConfig {
            url: mock_url.clone(),
            key: "kunci-uji-hub-saja".into(),
            bucket: "lampiran".into(),
        }),
        max_attachment_bytes: 4096,
    };
    let app = build_app(cfg).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let c = reqwest::Client::new();
    let form = reqwest::multipart::Form::new().part(
        "file",
        reqwest::multipart::Part::bytes(b"isi laporan".to_vec()).file_name("laporan.txt"),
    );
    let up: Value = c
        .post(format!("{base}/attachments"))
        .bearer_auth(ADMIN)
        .multipart(form)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(up["storage_backend"], "supabase");
    let hash = up["content_hash"].as_str().unwrap();
    assert_eq!(hash.len(), 64);
    let id = up["id"].as_i64().unwrap();

    // Objek mendarat di path immutable terikat hash, bukan di disk lokal.
    {
        let objects = store.lock().unwrap();
        assert_eq!(objects.len(), 1);
        assert!(objects.contains_key(&format!("attachments/{hash}/laporan.txt")));
    }
    assert_eq!(std::fs::read_dir(dir.join("att")).unwrap().count(), 0);
    // Kunci hanya dipakai hub ke Supabase.
    assert_eq!(seen_auth.lock().unwrap()[0], "Bearer kunci-uji-hub-saja");

    let down = c
        .get(format!("{base}/attachments/{id}"))
        .bearer_auth(ADMIN)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert_eq!(down, "isi laporan");

    let signed: Value = c
        .get(format!("{base}/attachments/{id}/signed-url"))
        .bearer_auth(ADMIN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(signed["signed_url"]
        .as_str()
        .unwrap()
        .starts_with(&format!("{mock_url}/storage/v1/object/sign/lampiran/attachments/{hash}/")));
}
