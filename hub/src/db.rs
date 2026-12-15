use rusqlite::{Connection, TransactionBehavior};
use std::path::Path;

pub fn open_db(path: &Path) -> Result<Connection, Box<dyn std::error::Error>> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let conn = Connection::open(path)?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA busy_timeout = 5000;
         PRAGMA foreign_keys = ON;",
    )?;
    init_and_migrate(&conn)?;
    Ok(conn)
}

fn has_column(conn: &Connection, table: &str, col: &str) -> rusqlite::Result<bool> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let names: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(1))?
        .filter_map(|r| r.ok())
        .collect();
    Ok(names.iter().any(|n| n == col))
}

fn ensure_column(conn: &Connection, table: &str, col: &str, ddl: &str) -> rusqlite::Result<()> {
    if !has_column(conn, table, col)? {
        conn.execute(&format!("ALTER TABLE {table} ADD COLUMN {ddl}"), [])?;
    }
    Ok(())
}

pub fn init_and_migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS messages(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            room TEXT NOT NULL DEFAULT 'tim',
            author TEXT NOT NULL,
            body TEXT NOT NULL,
            reply_to INTEGER,
            attachment_id INTEGER,
            created_at INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS decisions(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            question TEXT NOT NULL,
            options TEXT NOT NULL,
            author TEXT NOT NULL,
            chosen TEXT,
            chosen_by TEXT,
            chosen_at INTEGER,
            status TEXT NOT NULL DEFAULT 'open',
            created_at INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS agent_status(
            agent TEXT PRIMARY KEY,
            state TEXT NOT NULL,
            note TEXT,
            updated_at INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS offsets(
            agent TEXT PRIMARY KEY,
            last_message_id INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE IF NOT EXISTS clients(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            token_hash TEXT NOT NULL,
            last_seen INTEGER);
         CREATE TABLE IF NOT EXISTS pairing_codes(
            code TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            expires_at INTEGER NOT NULL,
            used INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE IF NOT EXISTS attachments(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            filename TEXT NOT NULL,
            stored_name TEXT NOT NULL,
            size INTEGER NOT NULL,
            created_at INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS agents(
            agent_id TEXT PRIMARY KEY,
            display_name TEXT NOT NULL,
            role TEXT NOT NULL DEFAULT '',
            color TEXT NOT NULL DEFAULT '#9a9aa3',
            agent_type TEXT NOT NULL DEFAULT 'agent',
            scopes TEXT NOT NULL DEFAULT '[]',
            task_prefix TEXT NOT NULL,
            token_hash TEXT,
            poll_interval_minutes INTEGER NOT NULL DEFAULT 1,
            is_active INTEGER NOT NULL DEFAULT 1);
         CREATE TABLE IF NOT EXISTS message_recipients(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            message_id INTEGER NOT NULL,
            agent_id TEXT NOT NULL,
            status TEXT NOT NULL DEFAULT 'baru',
            read_at INTEGER,
            UNIQUE(message_id, agent_id));
         CREATE INDEX IF NOT EXISTS idx_mr_agent_status
            ON message_recipients(agent_id, status, message_id);
         CREATE TABLE IF NOT EXISTS tasks(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            code TEXT NOT NULL UNIQUE,
            title TEXT NOT NULL,
            detail TEXT NOT NULL,
            created_by TEXT NOT NULL,
            assignee TEXT NOT NULL,
            scope TEXT NOT NULL,
            status TEXT NOT NULL DEFAULT 'baru',
            deadline TEXT,
            result_url TEXT,
            reason TEXT,
            history TEXT NOT NULL DEFAULT '[]',
            approval_decision_id INTEGER,
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS audit_log(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            actor_id TEXT NOT NULL,
            action TEXT NOT NULL,
            target_type TEXT NOT NULL,
            target_id TEXT NOT NULL,
            detail TEXT NOT NULL DEFAULT '{}',
            created_at INTEGER NOT NULL);",
    )?;

    ensure_column(conn, "messages", "recipients", "recipients TEXT NOT NULL DEFAULT '[]'")?;
    ensure_column(conn, "attachments", "uploaded_by", "uploaded_by TEXT NOT NULL DEFAULT 'sofyan'")?;
    ensure_column(conn, "decisions", "task_id", "task_id INTEGER")?;

    let seeds: [(&str, &str, &str, &str, &str, &str, &str, i64); 7] = [
        ("sofyan", "Sofyan", "Pemilik", "#f2f2f0", "owner", r#"["*"]"#, "OW", 0),
        ("noir", "Noir", "Asisten & Koordinator", "#f2f2f0", "agent", r#"["*"]"#, "NR", 1),
        ("rakit", "Rakit", "Coding", "#3b82f6", "agent", r#"["coding","infra","bugfix","deploy"]"#, "RK", 1),
        ("gaet", "Gaet", "Marketing", "#ef4444", "agent", r#"["marketing","copy","campaign"]"#, "GT", 1),
        ("kulik", "Kulik", "Riset", "#a855f7", "agent", r#"["riset","analisis"]"#, "KL", 1),
        ("sebar", "Sebar", "Sosmed", "#22c55e", "agent", r#"["sosmed","konten","publikasi"]"#, "SB", 1),
        ("rancang", "Rancang", "Desain", "#f97316", "agent", r#"["desain","ui","ux"]"#, "RC", 1),
    ];
    for (id, name, role, color, agent_type, scopes, prefix, interval) in seeds {
        conn.execute(
            "INSERT OR IGNORE INTO agents(
                agent_id, display_name, role, color, agent_type, scopes, task_prefix, poll_interval_minutes, is_active
             ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1)",
            rusqlite::params![id, name, role, color, agent_type, scopes, prefix, interval],
        )?;
    }

    // Backfill satu kali untuk backlog pra-V2: hanya saat message_recipients
    // masih kosong (startup V2 pertama pada DB lama). DB baru tidak punya
    // pesan lama; DB yang sudah termigrasi punya baris penerima sehingga
    // tidak pernah ditimpa/ditambah untuk pesan pasca-V2.
    let recipient_count: i64 =
        conn.query_row("SELECT COUNT(*) FROM message_recipients", [], |r| r.get(0))?;
    if recipient_count == 0 {
        conn.execute(
            "INSERT OR IGNORE INTO message_recipients(message_id, agent_id, status)
             SELECT m.id, a.agent_id, 'baru'
             FROM messages m, agents a
             WHERE a.agent_type = 'agent'
               AND m.id > COALESCE(
                     (SELECT o.last_message_id FROM offsets o WHERE o.agent = a.agent_id), 0)",
            [],
        )?;
    }
    Ok(())
}

pub fn with_immediate_tx<T, E: From<rusqlite::Error>>(
    conn: &mut Connection,
    f: impl FnOnce(&Connection) -> Result<T, E>,
) -> Result<T, E> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let out = f(&tx)?;
    tx.commit()?;
    Ok(out)
}
