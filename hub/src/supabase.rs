//! Wiring hub ke Supabase Storage (blob lampiran fase 1).
//!
//! Aturan yang dikunci tim:
//! - Bucket private, batas 25 MB ditegakkan bucket dan hub.
//! - Kunci Supabase hanya hidup di hub (env STB), tidak pernah dikirim ke app/agent.
//! - Signed URL dibuat sesaat saat diminta dan tidak pernah disimpan.
//! - Path objek immutable per versi dan terikat content_hash:
//!   `attachments/<sha256>/<filename>`, upload memakai `x-upsert: false`.
//!
//! Env yang dibaca (semua wajib untuk mengaktifkan):
//! `SUPABASE_URL`, `SUPABASE_SERVICE_ROLE_KEY` (alias `SUPABASE_SECRET_KEY`),
//! `SUPABASE_STORAGE_BUCKET` (alias `SUPABASE_BUCKET`).
//! Bila env belum lengkap hub tetap jalan dengan penyimpanan lokal lama,
//! dan nama env yang kurang dicatat di log tanpa mencetak nilainya.

use sha2::{Digest, Sha256};

#[derive(Clone)]
pub struct SupabaseConfig {
    pub url: String,
    pub key: String,
    pub bucket: String,
}

impl std::fmt::Debug for SupabaseConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SupabaseConfig")
            .field("url", &self.url)
            .field("key", &"<redacted>")
            .field("bucket", &self.bucket)
            .finish()
    }
}

fn env_first(names: &[&str]) -> Option<String> {
    names
        .iter()
        .filter_map(|n| std::env::var(n).ok())
        .map(|v| v.trim().to_string())
        .find(|v| !v.is_empty())
}

/// Baca konfigurasi dari env. `Ok(None)` bila tidak ada satu pun env
/// Supabase (mode lokal). `Err(nama)` bila sebagian terisi tapi tidak
/// lengkap, supaya salah konfigurasi tidak diam-diam jatuh ke lokal.
pub fn config_from_env() -> Result<Option<SupabaseConfig>, Vec<&'static str>> {
    let url = env_first(&["SUPABASE_URL"]);
    let key = env_first(&["SUPABASE_SERVICE_ROLE_KEY", "SUPABASE_SECRET_KEY"]);
    let bucket = env_first(&["SUPABASE_STORAGE_BUCKET", "SUPABASE_BUCKET"]);
    if url.is_none() && key.is_none() && bucket.is_none() {
        return Ok(None);
    }
    let mut missing = Vec::new();
    if url.is_none() {
        missing.push("SUPABASE_URL");
    }
    if key.is_none() {
        missing.push("SUPABASE_SERVICE_ROLE_KEY");
    }
    if bucket.is_none() {
        missing.push("SUPABASE_STORAGE_BUCKET");
    }
    if !missing.is_empty() {
        return Err(missing);
    }
    Ok(Some(SupabaseConfig {
        url: url.unwrap().trim_end_matches('/').to_string(),
        key: key.unwrap(),
        bucket: bucket.unwrap(),
    }))
}

pub fn content_hash(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Path objek immutable: terikat isi file, bukan nama bebas dari pengunggah.
pub fn object_path(hash: &str, filename: &str) -> String {
    format!("attachments/{hash}/{filename}")
}

#[derive(Clone)]
pub struct SupabaseStorage {
    cfg: SupabaseConfig,
    http: reqwest::Client,
}

impl SupabaseStorage {
    pub fn new(cfg: SupabaseConfig) -> Self {
        Self {
            cfg,
            http: reqwest::Client::new(),
        }
    }

    fn object_url(&self, path: &str) -> String {
        format!(
            "{}/storage/v1/object/{}/{}",
            self.cfg.url, self.cfg.bucket, path
        )
    }

    fn auth(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        req.header("apikey", &self.cfg.key)
            .bearer_auth(&self.cfg.key)
    }

    /// Upload immutable. Objek dengan path sama berarti isi sama
    /// (path memuat sha256), jadi konflik "already exists" dianggap sukses.
    pub async fn upload(&self, path: &str, data: Vec<u8>) -> Result<(), String> {
        let resp = self
            .auth(self.http.post(self.object_url(path)))
            .header("x-upsert", "false")
            .header("content-type", "application/octet-stream")
            .body(data)
            .send()
            .await
            .map_err(|e| format!("supabase upload gagal: {e}"))?;
        let status = resp.status();
        if status.is_success() {
            return Ok(());
        }
        let body = resp.text().await.unwrap_or_default();
        if status.as_u16() == 409 || body.contains("already exists") || body.contains("Duplicate") {
            return Ok(());
        }
        Err(format!("supabase upload ditolak {status}: {body}"))
    }

    pub async fn download(&self, path: &str) -> Result<Vec<u8>, String> {
        let resp = self
            .auth(self.http.get(self.object_url(path)))
            .send()
            .await
            .map_err(|e| format!("supabase download gagal: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("supabase download ditolak {}", resp.status()));
        }
        resp.bytes()
            .await
            .map(|b| b.to_vec())
            .map_err(|e| format!("supabase download gagal baca: {e}"))
    }

    /// Signed URL sesaat. Pemanggil tidak boleh menyimpannya.
    pub async fn signed_url(&self, path: &str, expires_in_secs: u64) -> Result<String, String> {
        let url = format!(
            "{}/storage/v1/object/sign/{}/{}",
            self.cfg.url, self.cfg.bucket, path
        );
        let resp = self
            .auth(self.http.post(url))
            .json(&serde_json::json!({ "expiresIn": expires_in_secs }))
            .send()
            .await
            .map_err(|e| format!("supabase sign gagal: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("supabase sign ditolak {}", resp.status()));
        }
        let value: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| format!("supabase sign gagal parse: {e}"))?;
        let signed = value
            .get("signedURL")
            .and_then(|v| v.as_str())
            .ok_or("supabase sign tanpa signedURL")?;
        Ok(join_signed_url(&self.cfg.url, signed))
    }
}

fn join_signed_url(base: &str, signed: &str) -> String {
    if signed.starts_with("http://") || signed.starts_with("https://") {
        return signed.to_string();
    }
    format!(
        "{}/storage/v1{}",
        base.trim_end_matches('/'),
        if signed.starts_with('/') {
            signed.to_string()
        } else {
            format!("/{signed}")
        }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_dan_path_terikat_isi() {
        let h = content_hash(b"halo");
        assert_eq!(h.len(), 64);
        assert_eq!(h, content_hash(b"halo"));
        assert_ne!(h, content_hash(b"halo2"));
        assert_eq!(
            object_path(&h, "laporan.pdf"),
            format!("attachments/{h}/laporan.pdf")
        );
    }

    #[test]
    fn signed_url_relativ_dijadikan_absolut() {
        assert_eq!(
            join_signed_url("https://x.supabase.co", "/object/sign/b/p?token=t"),
            "https://x.supabase.co/storage/v1/object/sign/b/p?token=t"
        );
        assert_eq!(
            join_signed_url("https://x.supabase.co/", "https://lain/p?token=t"),
            "https://lain/p?token=t"
        );
    }

    #[test]
    fn debug_tidak_membocorkan_kunci() {
        let cfg = SupabaseConfig {
            url: "https://x.supabase.co".into(),
            key: "rahasia-123".into(),
            bucket: "lampiran".into(),
        };
        assert!(!format!("{cfg:?}").contains("rahasia-123"));
    }
}
