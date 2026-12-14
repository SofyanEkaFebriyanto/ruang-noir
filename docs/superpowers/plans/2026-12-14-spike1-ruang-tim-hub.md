# Spike 1 Ruang Tim + Hub Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Buktikan ruang tim realtime yang sama di Linux dan Android, dengan hub Rust di STB, satu agent Noir membalas lewat watcher hub, dan satu keputusan selesai tanpa Telegram.

**Architecture:** Hub satu binary Rust (Axum, Tokio, rusqlite) di STB memegang SQLite dan lampiran, melayani WebSocket dan HTTPS ke klien Tauri 2 Linux dan Android, serta API polling untuk watcher agent. Klien berbagi UI web yang sama, Linux tiga kolom dengan kolom kiri dan kanan placeholder, Android tab dengan hanya Ruang Kerja berfungsi. Token perangkat masuk lewat pairing QR sekali pakai.

**Tech Stack:** Rust, Axum, Tokio, rusqlite, Tauri 2, UI web vanilla atau framework ringan pilihan builder, SQLite, WebSocket JSON.

**Spec:** `docs/superpowers/specs/2026-12-14-ruang-noir-app-design.md`

## Global Constraints

- Stack Rust, Tauri 2, Linux dan Android setara.
- Ruang tim wajib sama di semua perangkat, realtime antar klien.
- Akses dari luar rumah wajib sejak spike, TLS dan auth token keras sejak hari pertama, hub tidak terbuka tanpa auth.
- Pairing QR sekali pakai untuk enrollment perangkat. Token tidak pernah lewat chat atau screenshot.
- Ruang spike terpisah total dari Telegram, tanpa cermin dua arah. Telegram tidak dimatikan selama spike.
- Satu room saja. Mention @rakit, @gaet, @kulik, @sebar, @noir. Reply berkutipan. Lampiran file wajib. Tanpa edit dan hapus pesan.
- Keputusan: pilih sekali dan final, pilihan pertama menang, tanpa kedaluwarsa kecuali peminta menyebut batas waktu, jawaban bebas boleh sebagai pesan, permintaan bisa dari agent maupun Sofyan.
- Notifikasi Android lokal dari WebSocket, tanpa FCM.
- Agent lapor sebelum aksi yang butuh approve. Di spike hanya Noir yang terhubung.
- Build di VM Noir. Laptop Fedora Sofyan sisa sekitar 8,7 GB tidak dipasangi toolchain. STB root sisa 974 MB, /mnt sisa 44 GB ext4 commit=600.
- Database hub di root STB, lampiran di /mnt, backup snapshot harian database dan lampiran ke Google Drive Sofyan.
- Warna hitam, putih, biru, hijau, ungu, merah. Bukan emas. Anti-slop mode during.
- Tidak ada automasi sesi Muse dan tidak ada klik approve otomatis. Spike ini tidak menyentuh panel akun sama sekali.

## Review Focus

- Klien putus koneksi di tengah kirim pesan: pesan tidak dobel dan tidak hilang setelah reconnect.
- Dua perangkat memilih keputusan bersamaan: hanya pilihan pertama yang tercatat, perangkat lain melihat hasil final.
- Kode pairing QR dipakai dua kali atau setelah kedaluwarsa: ditolak.
- Lampiran besar atau nama file berbahaya: ditolak atau disimpan aman tanpa path traversal.
- Hub restart saat klien terhubung: klien reconnect dan sinkron sejak ID terakhir tanpa pesan dobel.

---

### Task 1: Hub inti, skema, dan auth token

**Files:**
- Create: `hub/Cargo.toml`
- Create: `hub/src/main.rs`
- Create: `hub/src/db.rs`
- Create: `hub/src/auth.rs`
- Test: `hub/tests/auth_db.rs`

**Interfaces:**
- Produces: `Db::open(path)`, tabel `messages`, `decisions`, `agent_status`, `offsets`, `clients`, `pairing_codes`, `attachments`.
- Produces: `auth::hash_token(token) -> String`, `auth::verify_token(db, token) -> Option<Client>`.
- Produces: binary hub membaca konfigurasi dari file lokal: alamat listen, path database, path lampiran.

- [ ] Tulis test gagal: token benar diterima, token salah ditolak, token tersimpan sebagai hash bukan teks asli.
- [ ] Jalankan test, pastikan gagal karena fungsi belum ada.
- [ ] Implementasikan skema dan auth minimal sampai test lulus.
- [ ] Jalankan `cargo test` di hub, semua hijau.
- [ ] Commit.

### Task 2: API pesan, keputusan, dan polling agent

**Files:**
- Create: `hub/src/api.rs`
- Create: `hub/src/events.rs`
- Modify: `hub/src/main.rs`
- Test: `hub/tests/api.rs`

**Interfaces:**
- Consumes: `Db`, `auth::verify_token` dari Task 1.
- Produces: `POST /messages`, `GET /messages?since_id=&limit=`, `POST /decisions`, `POST /decisions/:id/choose`, `GET /agent/poll?since_id=`, `POST /agent/status`.
- Produces: event JSON `message.created`, `decision.created`, `decision.resolved`, `agent_status.changed`.

- [ ] Tulis test gagal: kirim pesan lalu ambil sejak offset, mention dan reply_to tersimpan, keputusan dipilih sekali dan pilihan kedua ditolak, polling agent memajukan offset termasuk pesan yang tidak dibalas.
- [ ] Jalankan test, pastikan gagal.
- [ ] Implementasikan endpoint dan event sampai test lulus.
- [ ] Jalankan `cargo test`, semua hijau.
- [ ] Commit.

### Task 3: WebSocket realtime dan sinkron ulang

**Files:**
- Create: `hub/src/ws.rs`
- Modify: `hub/src/main.rs`
- Test: `hub/tests/ws.rs`

**Interfaces:**
- Consumes: event dari Task 2, auth dari Task 1.
- Produces: `GET /ws` dengan auth token, klien mengirim `last_message_id` saat connect, hub mengirim pesan yang terlewat lalu event live.

- [ ] Tulis test gagal: dua klien terhubung, pesan dari satu muncul di lain, klien yang reconnect menerima pesan terlewat tepat sekali.
- [ ] Jalankan test, pastikan gagal.
- [ ] Implementasikan WebSocket sampai test lulus.
- [ ] Jalankan `cargo test`, semua hijau.
- [ ] Commit.

### Task 4: Pairing QR sekali pakai

**Files:**
- Create: `hub/src/pairing.rs`
- Modify: `hub/src/api.rs`
- Test: `hub/tests/pairing.rs`

**Interfaces:**
- Consumes: `clients` dan `pairing_codes` dari Task 1.
- Produces: `POST /pairing/codes` hanya untuk admin lokal, `POST /pairing/redeem` menukar kode jadi token perangkat, kode berumur pendek dan mati setelah dipakai.

- [ ] Tulis test gagal: kode valid menghasilkan token yang bisa auth, kode yang sama dipakai lagi ditolak, kode kedaluwarsa ditolak.
- [ ] Jalankan test, pastikan gagal.
- [ ] Implementasikan pairing sampai test lulus.
- [ ] Jalankan `cargo test`, semua hijau.
- [ ] Commit.

### Task 5: Lampiran file

**Files:**
- Create: `hub/src/attachments.rs`
- Modify: `hub/src/api.rs`
- Test: `hub/tests/attachments.rs`

**Interfaces:**
- Consumes: pesan dari Task 2, path lampiran dari konfigurasi Task 1.
- Produces: `POST /attachments` multipart dengan batas ukuran, `GET /attachments/:id` dengan auth, metadata di tabel `attachments`.

- [ ] Tulis test gagal: unggah dan unduh file utuh, file melebihi batas ditolak, nama file dengan path traversal disimpan aman, unduh tanpa auth ditolak.
- [ ] Jalankan test, pastikan gagal.
- [ ] Implementasikan lampiran sampai test lulus.
- [ ] Jalankan `cargo test`, semua hijau.
- [ ] Commit.

### Task 6: Klien Tauri Linux, ruang tim

**Files:**
- Create: `app/src-tauri/Cargo.toml`
- Create: `app/src-tauri/src/main.rs`
- Create: `app/ui/index.html`
- Create: `app/ui/app.js`
- Create: `app/ui/style.css`

**Interfaces:**
- Consumes: API dan WebSocket hub dari Task 2 dan 3, pairing dari Task 4.
- Produces: jendela tiga kolom, kolom tengah ruang tim berfungsi penuh, kolom kiri dan kanan placeholder berlabel, token tersimpan di secure storage OS.

- [ ] Bangun UI ruang tim: daftar pesan, kirim pesan, mention, reply berkutipan, lampiran, kartu keputusan dengan tombol pilihan.
- [ ] Hubungkan WebSocket dengan reconnect dan sinkron sejak ID terakhir.
- [ ] Verifikasi manual di VM: dua instance klien, pesan dan keputusan realtime dua arah, restart hub tidak membuat pesan dobel.
- [ ] Commit.

### Task 7: Klien Android, ruang tim dan notifikasi lokal

**Files:**
- Modify: `app/src-tauri/` untuk target Android
- Modify: `app/ui/` untuk layout tab
- Create: `app/ui/pairing.js`

**Interfaces:**
- Consumes: UI dan API yang sama dari Task 6, pairing QR dari Task 4.
- Produces: APK sideload, tab Ruang Kerja berfungsi, tab lain placeholder, scan QR pairing, notifikasi lokal saat permintaan keputusan masuk.

- [ ] Tambahkan target Android Tauri, layout tab bawah, scan QR pairing, token di secure storage Android.
- [ ] Notifikasi lokal dari event WebSocket `decision.created` dan `agent_status.changed` ke waiting_approve.
- [ ] Build APK di VM, pasang di HP Sofyan atas izinnya, verifikasi pesan HP muncul di Linux realtime dan sebaliknya.
- [ ] Commit.

### Task 8: Deploy hub ke STB dan akses luar rumah

**Files:**
- Create: `hub/deploy/README.md`
- Create: `hub/deploy/ruang-noir-hub.service`

**Interfaces:**
- Consumes: binary hub dari Task 1 sampai 5.
- Produces: hub jalan sebagai service di STB, database di root, lampiran di /mnt, terjangkau dari luar rumah lewat tunnel yang sudah ada dengan TLS dan auth.

- [ ] Cross-compile hub untuk arsitektur STB di VM, ukur ukuran binary dan kebutuhan disk sebelum deploy.
- [ ] Minta izin Sofyan sebelum menyentuh STB. Pasang service, konfigurasi path database dan lampiran, token admin lokal.
- [ ] Sambungkan tunnel dan TLS, verifikasi dari jaringan luar: tanpa token ditolak, dengan token ruang tim jalan.
- [ ] Commit.

### Task 9: Watcher Noir ke hub dan keputusan ujung ke ujung

**Files:**
- Create: `watcher/hub_watcher.py`
- Create: `watcher/README.md`

**Interfaces:**
- Consumes: `GET /agent/poll`, `POST /messages`, `POST /decisions`, `POST /agent/status` dari Task 2.
- Produces: watcher per menit untuk Noir saja, offset persisten, balasan dan permintaan keputusan ke ruang tim, status waiting_approve sebelum aksi approve.

- [ ] Tulis watcher mengikuti pola watcher Telegram yang terbukti: baca sejak offset, proses, majukan offset termasuk pesan tanpa balasan.
- [ ] Pasang sebagai cron per menit di akun Noir, token watcher dari file konfigurasi lokal.
- [ ] Verifikasi ujung ke ujung bersama Sofyan: pesan dari Android, balasan Noir muncul di Android dan Linux, satu permintaan keputusan dipilih Sofyan dan watcher mencatat hasilnya, tanpa Telegram.
- [ ] Commit.

### Task 10: Backup Google Drive

**Files:**
- Create: `hub/deploy/backup.sh`
- Modify: `hub/deploy/README.md`

**Interfaces:**
- Consumes: database dan lampiran hub dari Task 8.
- Produces: snapshot harian database dan lampiran terunggah ke Google Drive Sofyan, retensi snapshot tercatat.

- [ ] Buat snapshot konsisten SQLite dan arsip lampiran baru sejak snapshot terakhir.
- [ ] Unggah ke Google Drive lewat konektor yang sudah terhubung, verifikasi file ada dan ukurannya masuk akal.
- [ ] Uji pulih: unduh snapshot, buka database, hitung pesan, cocokkan dengan hub hidup.
- [ ] Commit.
