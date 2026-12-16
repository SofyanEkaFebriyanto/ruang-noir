# Hub V2: Isolasi 4 Lapis, Mesin Tugas, & MCP Hybrid — Design

Tanggal: 15 Desember 2026
Status: disetujui Sofyan (bagian 1–3) pada 15 Desember 2026
Branch kerja: `feat/hub-v2-multi-agent`
Referensi:
- `docs/superpowers/specs/2026-12-14-ruang-noir-app-design.md`
- `panduan-hub-multi-akun-muse.pdf` (*Hub Multi-Akun Muse*)

---

## Ringkasan & Pemecahan Sub-Proyek

Adaptasi penuh arsitektur multi-agen dari *Panduan Hub Multi-Akun Muse* ke **Ruang Noir** dipecah menjadi dua sub-proyek berurutan:

1. **Sub-proyek 1 (dokumen ini — `hub/` & `watcher/`)**:
   Membangun fondasi isolasi 4 lapis, registry & token per-agent, routing pesan multi-mention + koordinator `noir`, mesin status tugas `tasks` dengan penegakan `scopes` ketat, jejak `audit_log`, endpoint **MCP Streamable HTTP (`/mcp`)** dengan 8 tools, serta upgrade **`GET /agent/poll` + `watcher/hub_watcher.py`** untuk mode hybrid (`peek` & `consume`). Klien Tauri yang ada (`app/ui/index.html`) tetap berjalan tanpa putus.
2. **Sub-proyek 2 (menyusul setelah Sub-proyek 1 selesai — `app/`)**:
   Membangun UI V2 di Ruang Noir App: mengganti placeholder kolom kiri (`Tooling, menyusul` & `Conversation, menyusul`) dengan Papan Tugas interaktif dan filter inbox/topik, serta menambah badge penerima, warna identitas pesan, dan autocomplete `@mention` di Ruang Tim.

---

## Batasan yang Dipertahankan

- Stack Rust satu binary di STB (`axum`, `tokio`, `rusqlite`), SQLite satu file di root STB, lampiran di `/mnt`, di belakang tunnel + TLS.
- Token & kredensial disimpan sebagai hash SHA-256 di database; token asli hanya muncul satu kali saat pembuatan/rotasi.
- Tidak ada automasi sesi Muse atau klik approve permission Muse otomatis.
- Batas wake-up agent Muse tetap mengikuti ritme polling minimal 1 menit; komunikasi klien Linux ↔ Android tetap realtime via WebSocket.

---

## 1. Struktur Modul `hub/`

`hub/src/lib.rs` dipecah menjadi modul-modul dengan satu sumber logika domain (`core.rs`):

- `hub/src/db.rs` — koneksi SQLite (WAL mode, `busy_timeout = 5000`), inisialisasi & migrasi idempoten skema lama ke V2.
- `hub/src/auth.rs` — hash SHA-256 token, pembangkitan token acak, resolusi `Caller::Owner` vs `Caller::Agent(agent_id)`, serta guard otorisasi endpoint.
- `hub/src/routing.rs` — parser `@mention` (`@<agent_id>`, `@semua`, fallback `noir`) dan resolusi penerima dari tabel `agents`.
- `hub/src/tasks.rs` — generator kode tugas per prefix (`RK-001`, dll.), validasi `scopes`, dan validasi transisi mesin status satu arah.
- `hub/src/core.rs` — operasi atomik lintas REST, MCP, dan Watcher: kirim pesan, ambil pesan baru, buat/ambil/ubah/setujui/tolak tugas, dan pencatatan `audit_log`.
- `hub/src/mcp.rs` — handler protokol MCP Streamable HTTP (`POST /mcp`, `GET /mcp`, `DELETE /mcp`) + sesi `Mcp-Session-Id` + 8 tools.
- `hub/src/api.rs` — endpoint REST untuk klien App, admin manajemen token agent, tugas pemilik, lampiran, pairing, dan `/agent/poll`.
- `hub/src/ws.rs` — WebSocket `/ws` khusus `Caller::Owner` dengan replay pesan terlewat dan broadcast event realtime.
- `hub/src/lib.rs` — `Config`, `AppState`, perakitan router Axum, dan re-export publik.

---

## 2. Skema SQLite & Migrasi (`db.rs`)

Semua tabel existing (`messages`, `decisions`, `agent_status`, `offsets`, `clients`, `pairing_codes`, `attachments`) dipertahankan agar database Spike 1 tetap kompatibel.

### Kolom Tambahan pada Tabel Existing (Migrasi Idempoten)

Migrasi mengecek `PRAGMA table_info(<table>)` sebelum menjalankan `ALTER TABLE`:
- `messages`: tambah `recipients TEXT NOT NULL DEFAULT '[]'` (JSON array penerima, mis. `["rakit","rancang"]`, `["semua"]`, atau `["owner"]`).
- `attachments`: tambah `uploaded_by TEXT NOT NULL DEFAULT 'sofyan'`.
- `decisions`: tambah `task_id INTEGER` (nullable; menautkan kartu `decision` jembatan ke `tasks.id`).

### Tabel Baru

```sql
CREATE TABLE IF NOT EXISTS agents (
    agent_id TEXT PRIMARY KEY,
    display_name TEXT NOT NULL,
    role TEXT NOT NULL DEFAULT '',
    color TEXT NOT NULL DEFAULT '#9a9aa3',
    agent_type TEXT NOT NULL DEFAULT 'agent', -- 'agent' | 'owner'
    scopes TEXT NOT NULL DEFAULT '[]',        -- JSON array string
    task_prefix TEXT NOT NULL,                -- mis. 'RK', 'NR'
    token_hash TEXT,                          -- NULL untuk owner
    poll_interval_minutes INTEGER NOT NULL DEFAULT 1,
    is_active INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE IF NOT EXISTS message_recipients (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    message_id INTEGER NOT NULL,
    agent_id TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'baru',      -- 'baru' | 'dibaca'
    read_at INTEGER,
    UNIQUE(message_id, agent_id)
);

CREATE INDEX IF NOT EXISTS idx_mr_agent_status
    ON message_recipients(agent_id, status, message_id);

CREATE TABLE IF NOT EXISTS tasks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    code TEXT NOT NULL UNIQUE,                -- mis. 'RK-001'
    title TEXT NOT NULL,
    detail TEXT NOT NULL,
    created_by TEXT NOT NULL,
    assignee TEXT NOT NULL,
    scope TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'baru',
    deadline TEXT,
    result_url TEXT,
    reason TEXT,
    history TEXT NOT NULL DEFAULT '[]',       -- JSON array [{from,to,by,at,note}]
    approval_decision_id INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS audit_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    actor_id TEXT NOT NULL,
    action TEXT NOT NULL,
    target_type TEXT NOT NULL,
    target_id TEXT NOT NULL,
    detail TEXT NOT NULL DEFAULT '{}',        -- JSON
    created_at INTEGER NOT NULL
);
```

### Seed Bawaan `agents` (`INSERT OR IGNORE`)

| `agent_id` | `display_name` | `role` | `color` | `agent_type` | `scopes` | `task_prefix` | `poll_interval_minutes` |
|---|---|---|---|---|---|---|---|
| `sofyan` | `Sofyan` | `Pemilik` | `#f2f2f0` | `owner` | `["*"]` | `OW` | `0` |
| `noir` | `Noir` | `Asisten & Koordinator` | `#f2f2f0` | `agent` | `["*"]` | `NR` | `1` |
| `rakit` | `Rakit` | `Coding` | `#3b82f6` | `agent` | `["coding","infra","bugfix","deploy"]` | `RK` | `1` |
| `gaet` | `Gaet` | `Marketing` | `#ef4444` | `agent` | `["marketing","copy","campaign"]` | `GT` | `1` |
| `kulik` | `Kulik` | `Riset` | `#a855f7` | `agent` | `["riset","analisis"]` | `KL` | `1` |
| `sebar` | `Sebar` | `Sosmed` | `#22c55e` | `agent` | `["sosmed","konten","publikasi"]` | `SB` | `1` |
| `rancang` | `Rancang` | `Desain` | `#f97316` | `agent` | `["desain","ui","ux"]` | `RC` | `1` |

---

## 3. Autentikasi, Isolasi 4 Lapis, & Manajemen Token (`auth.rs`)

### Resolusi Pemanggil (`Caller`)

Setiap request ber-Bearer token dievaluasi berurutan:
1. Cocok dengan `cfg.admin_token` → `Caller::Owner { actor: "sofyan", is_admin: true }`.
2. Hash SHA-256 cocok di `clients.token_hash` → `Caller::Owner { actor: "sofyan", is_admin: false }`.
3. Hash SHA-256 cocok di `agents.token_hash` dengan `agent_type = 'agent'` AND `is_active = 1` → `Caller::Agent { agent_id }`.
4. Tidak cocok / `is_active = 0` → `401 Unauthorized`.

### Isolasi Akses Endpoint

- **Identitas server-side**: `author`, `created_by`, dan `actor_id` selalu diambil dari `Caller` (`"sofyan"` untuk `Owner`, `agent_id` untuk `Agent`), bukan dipercaya dari field body request (field `author` di `POST /messages` bersifat opsional dan selalu ditimpa identitas `Caller`).
- **Endpoint khusus `Caller::Owner`**:
  - `GET /messages`, `GET /ws` — token agent ditolak `403 Forbidden` (menutup kebocoran riwayat global).
  - `POST /decisions/{id}/choose`, `POST /tasks/{id}/approve`, `POST /tasks/{id}/reject` — token agent ditolak `403 Forbidden`.
- **Endpoint khusus Admin (`is_admin == true` / `HUB_ADMIN_TOKEN`)**:
  - `POST /pairing/codes`
  - `GET /admin/agents` — daftar semua baris `agents` tanpa `token_hash`.
  - `POST /admin/agents/{agent_id}/token` — membuat atau merotasi token agent (`rn_<agent_id>_<40_hex_acak>`), menyimpan SHA-256 ke `agents.token_hash`, mengembalikan token asli **sekali saja**, serta menghapus sesi MCP aktif milik `agent_id` tersebut dan mencatat `audit_log`.
  - `POST /admin/agents/{agent_id}/active` (`{ is_active: bool }`) — mengaktifkan/menonaktifkan agent.
- **Lampiran (`GET /attachments/{id}`)**:
  - `Caller::Owner` boleh mengunduh semua lampiran.
  - `Caller::Agent(me)` hanya boleh mengunduh jika `attachments.uploaded_by == me` **atau** ada baris di `messages` dengan `attachment_id = id` yang memiliki record di `message_recipients` untuk `agent_id = me`. Selain itu ditolak `403 Forbidden`.
- **Status Agent (`POST /agent/status`)**:
  - Field `agent` pada JSON opsional untuk `Caller::Agent(me)` (default `me`); jika dikirim dan berbeda dari `me` → ditolak `403 Forbidden`. Untuk `Caller::Owner`, field `agent` wajib diisi.

---

## 4. Routing Pesan (`routing.rs`)

### Pesan dari `Caller::Owner` (`POST /messages`)

1. Pindai `body` untuk token `@([a-zA-Z0-9_-]+)` yang diawali awal string atau karakter non-alfanumerik (bukan bagian dari alamat email seperti `nama@domain.com`), dinormalisasi huruf kecil.
2. Jika ditemukan `@semua` → penerima adalah seluruh agent dengan `agent_type = 'agent' AND is_active = 1`.
3. Jika ditemukan satu atau lebih `@<agent_id>` yang cocok dengan agent aktif (`agent_type = 'agent' AND is_active = 1`) → penerima adalah daftar unik sesuai urutan kemunculan (**multi-mention diizinkan**).
4. Jika tidak ada `@mention` valid → fallback ke `["noir"]` selama `noir` aktif; bila `noir` nonaktif, tidak ada baris `message_recipients` yang dibuat (`recipients = []`), pesan tetap tersimpan untuk Ruang Tim `Owner`.
5. Untuk tiap penerima, masukkan baris `(message_id, agent_id, 'baru')` ke `message_recipients`. Simpan JSON penerima ke `messages.recipients`.

### Pesan dari `Caller::Agent(me)`

- **Lewat MCP `kirim_pesan(ke, isi, reply_to?)`**:
  - `ke` bertipe string atau array string:
    - `"owner"` atau `"sofyan"` → `recipients = ["owner"]` (tampil di Ruang Tim Sofyan, **tidak** masuk `message_recipients` agent lain).
    - `"semua"` → `recipients = ["semua"]`, membuat `message_recipients` untuk seluruh agent aktif selain pengirim `me` agar tidak terjadi self-loop.
    - Satu atau beberapa `<agent_id>` aktif → validasi tiap target aktif, buat baris `message_recipients` untuk masing-masing target (jika ada target yang tidak dikenal/nonaktif, kembalikan error validasi jelas).
- **Lewat REST `POST /messages` dengan token agent**:
  - Memakai parser `@mention` yang sama jika `body` mengandung `@<agent_id>` atau `@semua`; bila tidak ada mention, dianggap ditujukan ke `"owner"` (bukan kembali ke `noir` agar balasan agent ke Sofyan tidak memantul ke koordinator).

---

## 5. Mesin Status Tugas & Validasi `scopes` (`tasks.rs`)

### Pembuatan Tugas (`buat_tugas` & `POST /tasks`)

- Parameter: `untuk` (`agent_id`), `judul`, `detail`, `wilayah` (`scope`), `deadline` (opsional).
- Validasi penerima: `untuk` harus ada di `agents` dengan `agent_type = 'agent' AND is_active = 1`.
- Validasi `scope` (Lapis 4): `scopes` milik `untuk` harus mengandung `"*"` atau `wilayah` (exact match case-insensitive). Jika tidak cocok:
  - Tolak dengan error terstruktur (`403 Forbidden` di REST / `isError: true` di MCP).
  - Tulis `audit_log` dengan `action = "task.scope_rejected"`.
- Pembuatan kode tugas di dalam transaksi `BEGIN IMMEDIATE`:
  - Ambil `task_prefix` milik `untuk`.
  - Hitung nomor urut berikutnya dari `tasks` untuk prefix tersebut:
    `SELECT COALESCE(MAX(CAST(SUBSTR(code, LENGTH(?1) + 2) AS INTEGER)), 0) + 1 FROM tasks WHERE code LIKE ?2` (dengan `?1 = prefix`, `?2 = "{prefix}-%"`).
  - Format `code = format!("{prefix}-{next:03}")` (mis. `RK-001`).

### Transisi Status Satu Arah

Daftar status sah: `baru`, `diambil`, `dikerjakan`, `menunggu_persetujuan`, `selesai`, `ditolak`, `terblokir` (`selesai` dan `ditolak` bersifat final/terminal; perubahan lanjutan membutuhkan pembuatan tugas baru).

- **`ambil_tugas(id_atau_code)`** (khusus `Caller::Agent(me)`):
  - Eksekusi atomik di dalam `BEGIN IMMEDIATE`:
    `UPDATE tasks SET status = 'diambil', ... WHERE (id = ?1 OR code = ?2) AND assignee = ?3 AND status = 'baru'`
  - Jika 0 baris terubah: periksa apakah tugas tidak ada (`404`), bukan milik `me` (`403`), atau sudah diambil/status bukan `baru` (`409 Conflict`).
- **`update_tugas(id_atau_code, status, hasil?, alasan?)`** (khusus `Caller::Agent(me)`, wajib `assignee == me`):
  - Transisi sah untuk agent:
    - `baru` → `diambil` | `ditolak` | `terblokir`
    - `diambil` → `dikerjakan` | `terblokir` | `ditolak`
    - `dikerjakan` → `menunggu_persetujuan` | `terblokir`
    - `terblokir` → `dikerjakan` | `ditolak`
  - **Aturan wajib**:
    - `status == "selesai"` dari `Caller::Agent` selalu ditolak `403 Forbidden` (hanya `Owner` yang boleh memfinalisasi).
    - Transisi ke `ditolak` atau `terblokir` wajib `alasan` non-kosong (`400 Bad Request` bila kosong).
    - Transisi lain di luar peta di atas → `409 Conflict`.
  - Setiap transisi menambah entri ke JSON `tasks.history`, mencatat `audit_log`, dan mem-broadcast event WS `task.updated`.
- **Jembatan Persetujuan Fase 1 (`menunggu_persetujuan`)**:
  - Ketika agent memindahkan tugas ke `menunggu_persetujuan`, di dalam transaksi yang sama Hub otomatis membuat baris `decisions` tertaut (`task_id = task.id`, `question = "[Tugas {code}] {title} — setujui hasil?"`, `options = ["Setujui", "Tolak / Revisi"]`, `author = me`), menyimpan `tasks.approval_decision_id`, lalu memancarkan `decision.created` dan `task.updated`.
  - Jika Sofyan memilih di `POST /decisions/{id}/choose` pada decision tertaut:
    - `"Setujui"` → memindahkan tugas terkait dari `menunggu_persetujuan` ke `selesai`.
    - `"Tolak / Revisi"` → memindahkan tugas terkait dari `menunggu_persetujuan` ke `ditolak` dengan `reason = "Ditolak via Ruang Tim"`.
- **Endpoint Tugas untuk Pemilik (`Caller::Owner`)**:
  - `POST /tasks` (`{ untuk, judul, detail, wilayah, deadline? }`, `created_by` otomatis `"sofyan"`) — Sofyan dapat membuat tugas langsung ke agent (tetap tunduk pada validasi `scopes`).
  - `GET /tasks?status=&assignee=` — daftar tugas untuk klien App (agent memakai MCP `daftar_tugas`).
  - `POST /tasks/{id_atau_code}/approve` (`{ note? }`) — `menunggu_persetujuan → selesai`, sekaligus menandai `approval_decision_id` menjadi `resolved` jika masih `open`.
  - `POST /tasks/{id_atau_code}/reject` (`{ reason }` wajib non-kosong) — `menunggu_persetujuan → ditolak`, sekaligus menandai `approval_decision_id` menjadi `resolved` jika masih `open`.
  - `GET /audit?limit=&actor=` — membaca jejak `audit_log` (khusus `Owner`).

---

## 6. Protokol MCP Streamable HTTP (`/mcp`) (`mcp.rs`)

### Transport & Sesi

- Endpoint: `POST /mcp`, `GET /mcp`, `DELETE /mcp`.
- Wajib `Authorization: Bearer <token_agent>` (`Caller::Agent` saja; `Caller::Owner` ditolak `403` karena `/mcp` khusus runtime agent).
- Sesi disimpan in-memory pada `AppState` (`HashMap<String, McpSession>` dengan `session_id`, `agent_id`, `initialized`, `last_active_at`).
- Alur JSON-RPC 2.0 pada `POST /mcp`:
  - `initialize`: membuat `Mcp-Session-Id` baru yang terikat ke `caller.agent_id`, membalas `protocolVersion` (mengikuti versi yang diminta klien jika didukung, mis. `"2025-03-26"` atau `"2024-11-05"`), `capabilities: { "tools": {} }`, dan `serverInfo: { "name": "ruang-noir-hub", "version": "0.2.0" }`, serta header `Mcp-Session-Id`.
  - `notifications/initialized`: memeriksa header `Mcp-Session-Id` milik `caller.agent_id`, menandai `initialized = true`, membalas `202 Accepted`.
  - `tools/list`, `tools/call`, `ping`: wajib header `Mcp-Session-Id` valid, `session.agent_id == caller.agent_id`, dan `initialized == true`; jika tidak ada/tidak valid → `400 Bad Request` (JSON-RPC error).
  - Respons `POST /mcp` mengembalikan `application/json` (atau `text/event-stream` dengan event `message` tunggal bila header `Accept` klien hanya menerima SSE tanpa `application/json`, atau mendukung keduanya sesuai praktik Streamable HTTP).
- `GET /mcp`: dengan Bearer + `Mcp-Session-Id` valid, mengembalikan stream SSE keepalive (`: keepalive\n\n`) agar klien MCP Streamable HTTP yang membuka channel GET tidak error 405.
- `DELETE /mcp`: menghapus sesi `Mcp-Session-Id` milik `caller.agent_id` (`204 No Content`).

### Delapan Tool MCP

| Tool | Input | Perilaku & Catatan Isolasi |
|---|---|---|
| `siapa_saya` | `{}` | Mengembalikan profil agent dari token (`agent_id`, `display_name`, `role`, `scopes`, `task_prefix`, `poll_interval_minutes`). |
| `ambil_pesan_baru` | `{}` | Dalam transaksi `BEGIN IMMEDIATE`: ambil semua `messages` yang punya baris `message_recipients` dengan `agent_id = me AND status = 'baru'` (urut `id ASC`), ubah statusnya menjadi `'dibaca'` (`read_at = now()`), dan catat `audit_log`. |
| `kirim_pesan` | `{ ke, isi, reply_to? }` | `ke`: `"owner"` \| `<agent_id>` \| `string[]` \| `"semua"`. Simpan ke `messages` (`author = me`), buat `message_recipients`, broadcast `message.created` ke `/ws`, catat `audit_log`. |
| `buat_tugas` | `{ untuk, judul, detail, wilayah, deadline? }` | Validasi `scopes` penerima, generate `code`, simpan `tasks`, broadcast `task.created`, catat `audit_log`. |
| `ambil_tugas` | `{ id }` | `id` bisa angka atau `code` (mis. `"RK-001"`). Atomik `baru → diambil` hanya jika `assignee == me`. |
| `update_tugas` | `{ id, status, hasil?, alasan? }` | Hanya `assignee == me`; ikuti mesin status satu arah; agent dilarang ke `selesai`; jika ke `menunggu_persetujuan` buat jembatan `decision`. |
| `daftar_tugas` | `{ status?, hanya_milik_saya? }` | Mengembalikan daftar tugas (filter opsional `status` dan `assignee == me`). |
| `daftar_agen` | `{}` | Mengembalikan daftar `agents` aktif (`agent_id`, `display_name`, `role`, `color`, `agent_type`, `scopes`, `poll_interval_minutes`). Tidak pernah menyertakan `token_hash`. |

---

## 7. Hybrid Watcher (`GET /agent/poll` & `watcher/hub_watcher.py`)

### Upgrade `GET /agent/poll`

- Hanya menerima `Caller::Agent(me)`.
- Jika query `?agent=` diberikan dan nilainya `!= me` → tolak `403 Forbidden`.
- Parameter `?mode=peek | consume` (default `consume` bila parameter `mode` tidak diisi agar kompatibel dengan kontrak test REST lama; `watcher/hub_watcher.py` secara eksplisit mengirim `mode=peek` secara default):
  - **`mode=peek`**:
    - Mengembalikan `messages` milik `me` yang masih berstatus `'baru'` di `message_recipients`.
    - Mengembalikan `pending_tasks` milik `me` berstatus `'baru'`.
    - Mengembalikan `decisions` terbaru (maks 20) & `resolved_tasks` terbaru milik/dibuat oleh `me`.
    - **Tidak** mengubah status `'baru'` menjadi `'dibaca'` (sehingga aman dipanggil setiap 1 menit dengan 0 token LLM sebelum agent memanggil MCP `ambil_pesan_baru`).
  - **`mode=consume`**:
    - Sama seperti `peek`, ditambah menandai seluruh `messages` yang dikembalikan menjadi `'dibaca'` (`read_at = now()`) dan mencatat `audit_log`.

### Upgrade `watcher/hub_watcher.py`

- Membaca `config.json`: `hub_url`, `token`, `mode` (default `"peek"`), `quiet_when_empty` (default `false`). (Field `agent` opsional; identitas sebenarnya ditentukan oleh `token` di Hub.)
- Memanggil `GET /agent/poll?mode={mode}`.
- Menulis ringkasan ke `state.json` (`last_poll_at`, `pending_messages`, `pending_tasks`).
- Menghitung `has_work = len(messages) > 0 or len(pending_tasks) > 0`.
- Jika `quiet_when_empty` bernilai `true` dan `not has_work` → keluar sunyi dengan kode `0` tanpa output agar pemanggil cron tidak membangunkan sesi LLM.
- Selain itu → mencetak JSON `{ "has_work": ..., "messages": ..., "pending_tasks": ..., "resolved_decisions": ..., "resolved_tasks": ... }`.

---

## 8. Event WebSocket & Kompatibilitas Klien Fase 1

Event yang dipancarkan ke `/ws` (`Caller::Owner`):
- Existing: `message.created` (kini membawa field `recipients`), `decision.created`, `decision.resolved`, `agent_status.changed`.
- Baru: `task.created`, `task.updated`.
- Klien `app/ui/index.html` saat ini mengabaikan tipe event yang belum dikenal (`handleEvent` memakai `if/else if`), sehingga tetap berjalan normal sepanjang Fase 1 dan langsung dapat menyetujui tugas `menunggu_persetujuan` lewat kartu `decision` tertaut.

---

## 9. Rencana Pengujian (`cargo test` & Python)

Pengujian otomatis di `hub/tests/` mencakup:
1. **Migrasi & Regresi Spike 1**: database berisi skema Spike 1 dimigrasi bersih ke V2 tanpa kehilangan pesan lama; 5 alur Spike 1 tetap lulus (memakai token `Owner` untuk `/messages` & `/ws` dan token `Agent` untuk `/agent/poll` & `/agent/status`).
2. **Auth & Isolasi 4 Lapis**:
   - Token agent disimpan sebagai SHA-256; rotasi token memutus token lama dan sesi MCP lama tanpa memengaruhi agent lain.
   - Token agent ditolak (`403`) di `GET /messages`, `GET /ws`, `POST /decisions/{id}/choose`, `POST /tasks/{id}/approve`, dan `GET /attachments/{id}` milik pesan agent lain.
   - `author` tidak bisa dipalsukan di body JSON.
3. **Routing Multi-Mention & Koordinator**:
   - Pesan tanpa `@mention` hanya masuk ke `noir`.
   - Pesan `@rakit @rancang` masuk ke keduanya, tidak masuk ke `kulik`/`gaet`/`sebar`/`noir`.
   - `@semua` masuk ke seluruh agent aktif.
   - `kirim_pesan(ke="owner", ...)` tampil di `GET /messages` `Owner` dan tidak masuk ke inbox agent lain.
4. **Mesin Tugas & `scopes`**:
   - `buat_tugas` ke `rakit` dengan `wilayah = "desain"` ditolak (`403` + tercatat di `audit_log`).
   - `buat_tugas` ke `rakit` dengan `wilayah = "coding"` sukses menghasilkan `RK-001`.
   - `ambil_tugas` oleh `kulik` atas tugas `rakit` ditolak; 2 panggilan konkuren `ambil_tugas` oleh `rakit` hanya 1 yang sukses (`200` vs `409`).
   - Agent mencoba `update_tugas` loncat atau ke `selesai` ditolak.
   - Agent ke `menunggu_persetujuan` membuat linked `decision`; `Owner` memilih `"Setujui"` memindahkan tugas ke `selesai` dan menolak pengetukan kedua (`409`).
5. **MCP Streamable HTTP**:
   - `tools/call` tanpa sesi → `400`; token salah → `401`.
   - Urutan lengkap: `initialize` (cek header `Mcp-Session-Id`) → `notifications/initialized` (`202`) → `tools/list` (8 tools) → `siapa_saya` → `ambil_pesan_baru` → `kirim_pesan` → `buat_tugas` → `ambil_tugas` → `update_tugas` → `daftar_tugas` → `daftar_agen` (pastikan tidak ada `token_hash`).
6. **Watcher Hybrid**:
   - `GET /agent/poll?mode=peek` menampilkan pesan baru tapi panggilan MCP `ambil_pesan_baru` sesudahnya tetap menerima pesan yang sama; panggilan kedua `ambil_pesan_baru` kosong.
   - `GET /agent/poll?mode=consume` langsung menandai dibaca.
   - `GET /agent/poll?agent=rakit` memakai token `kulik` ditolak `403`.
   - Pengujian unit Python untuk `watcher/hub_watcher.py` (parsing respons, `has_work`, dan `quiet_when_empty`).
