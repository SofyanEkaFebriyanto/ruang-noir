use ruang_noir_hub::{build_app, Config};
use std::path::PathBuf;

#[tokio::main]
async fn main() {
    let cfg = Config {
        db_path: PathBuf::from(std::env::var("HUB_DB").unwrap_or_else(|_| "hub.db".into())),
        attachments_dir: PathBuf::from(
            std::env::var("HUB_ATTACHMENTS").unwrap_or_else(|_| "attachments".into()),
        ),
        admin_token: std::env::var("HUB_ADMIN_TOKEN").expect("HUB_ADMIN_TOKEN wajib diisi"),
        max_attachment_bytes: std::env::var("HUB_MAX_ATTACHMENT_MB")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(25)
            * 1024
            * 1024,
        supabase: match ruang_noir_hub::supabase::config_from_env() {
            Ok(cfg) => {
                if cfg.is_some() {
                    println!("supabase storage aktif untuk lampiran");
                }
                cfg
            }
            Err(missing) => {
                eprintln!(
                    "env supabase tidak lengkap, kurang: {}; lampiran tetap lokal",
                    missing.join(", ")
                );
                None
            }
        },
    };
    let addr = std::env::var("HUB_ADDR").unwrap_or_else(|_| "127.0.0.1:8097".into());
    let app = build_app(cfg).expect("gagal membangun hub");
    let listener = tokio::net::TcpListener::bind(&addr).await.expect("gagal bind");
    println!("ruang-noir-hub dengar di {addr}");
    axum::serve(listener, app).await.expect("server berhenti");
}
