use ruang_noir_hub::db::open_db;
use std::path::PathBuf;

fn temp_db(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "rn-backfill-{name}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("hub.db")
}

fn recipient_count(path: &PathBuf) -> i64 {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.query_row("SELECT COUNT(*) FROM message_recipients", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn owner_only_message_not_broadcast_on_restart() {
    let path = temp_db("owner-only");
    {
        let conn = open_db(&path).unwrap();
        conn.execute(
            "INSERT INTO messages(author, body, recipients, created_at)
             VALUES('sofyan', 'khusus owner', '[\"owner\"]', 1)",
            [],
        )
        .unwrap();
    }
    // Restart: backfill tidak boleh menyiarkan pesan owner-only ke agent.
    let _conn = open_db(&path).unwrap();
    assert_eq!(recipient_count(&path), 0);
}

#[test]
fn v2_db_without_marker_not_backfilled() {
    // DB V2 dari sebelum fix: tabel penerima ada tapi kosong, belum ada
    // marker. Startup versi fix tidak boleh backfill.
    let path = temp_db("v2-no-marker");
    {
        let conn = open_db(&path).unwrap();
        conn.execute("DELETE FROM meta WHERE key = 'backfill_v2_done'", [])
            .unwrap();
        conn.execute(
            "INSERT INTO messages(author, body, recipients, created_at)
             VALUES('sofyan', 'khusus owner', '[\"owner\"]', 1)",
            [],
        )
        .unwrap();
    }
    let _conn = open_db(&path).unwrap();
    assert_eq!(recipient_count(&path), 0);
}

#[test]
fn legacy_db_backfilled_once() {
    let path = temp_db("legacy");
    {
        // Skema pra-V2: belum ada message_recipients/agents/meta.
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE messages(
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                room TEXT NOT NULL DEFAULT 'tim',
                author TEXT NOT NULL,
                body TEXT NOT NULL,
                reply_to INTEGER,
                attachment_id INTEGER,
                created_at INTEGER NOT NULL);
             CREATE TABLE offsets(
                agent TEXT PRIMARY KEY,
                last_message_id INTEGER NOT NULL DEFAULT 0);
             INSERT INTO messages(author, body, created_at)
             VALUES('sofyan', 'backlog lama', 1);",
        )
        .unwrap();
    }
    {
        let _conn = open_db(&path).unwrap();
    }
    // 6 agent menerima backlog lama.
    assert_eq!(recipient_count(&path), 6);
    // Restart berikutnya tidak menambah baris.
    let _conn = open_db(&path).unwrap();
    assert_eq!(recipient_count(&path), 6);
}
