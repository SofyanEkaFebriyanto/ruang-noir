# Realtime Wake-up Bridge (Eliminasi Jeda 1 Menit Watcher) — Design

Tanggal: 17 Desember 2026
Status: Draft implementasi awal (adaptasi pola `muse-workspace`)

## Intent

Saat ini `watcher/hub_watcher.py` berjalan lewat cron dengan jeda minimal 1 menit di VM tiap akun Muse. Di sisi lain, aplikasi desktop `ruang-noir` sudah terhubung ke Hub lewat WebSocket (`/ws`) secara realtime.

Tujuannya: saat pesan `@mention` atau tugas baru masuk di Hub, `ruang-noir` bisa langsung **membangunkan sesi Muse agent terkait dalam hitungan detik** tanpa menunggu polling cron berikutnya, sementara `hub_watcher.py` tetap dipertahankan sebagai fallback saat app sedang ditutup.

## Goals

- Memangkas jeda bangun agent dari hingga 60 detik menjadi hitungan detik saat app `ruang-noir` aktif.
- Tidak merusak mekanisme `peek` + `ack` di `hub` / `hub_watcher.py` (pesan tidak hilang atau dobel).
- Tetap melarang klik otomatis pada kartu permission/Approve bawaan Muse.
- Mencegah spam dengan cooldown per agent dan tidak menimpa draft teks yang sedang diketik pengguna di kotak pesan.

## Non-goals

- Tidak menghapus `watcher/hub_watcher.py` (tetap jadi fallback saat laptop mati/offline).
- Tidak menyetir/menyetujui kartu permission bawaan Muse secara otomatis.
- Tidak membangun ulang UI chat Muse atau menggantikan sesi login profil terpisah.

## Approaches

1. **Injeksi DOM via WebView Tauri (`wake_agent` + WS trigger) — DIPILIH**
   - Mengadaptasi pola `send.js` dan `submit.js` dari `muse-workspace` melalui `webview.eval(...)`.
   - Kelebihan: langsung menghilangkan jeda 1 menit tanpa infrastruktur baru; tetap memakai sesi login yang sudah ada.
   - Tukaran: rapuh bila selector DOM `muse.ai` berubah; butuh jeda cooldown agar tidak spam saat burst pesan.
2. **Tetap polling cron 1 menit saja**
   - Paling stabil terhadap perubahan UI Muse, tetapi tidak menjawab masalah jeda 1 menit.
3. **Menjaga 6 webview hidup terus-menerus di background**
   - Memakan RAM/CPU terlalu besar untuk WebKitGTK di laptop Sofyan; ditolak.

## Desain Singkat

- **`app/src-tauri/src/scripts/send.js`**: mengisi kotak pesan Muse (`textarea`, `contenteditable`, `[role="textbox"]`) hanya bila kotak kosong atau `append` diaktifkan, memakai setter React-safe untuk `textarea`.
- **`app/src-tauri/src/scripts/submit.js`**: mencari dan menekan tombol kirim di sekitar kotak pesan (tidak menyentuh tombol lain seperti Approve).
- **`app/src-tauri/src/scripts/probe.js`**: membaca status ringan halaman (`loggedIn`, `working`, `needsApproval`) untuk kebutuhan badge & penundaan injeksi saat agent masih bekerja atau butuh login.
- **`app/src-tauri/src/bridge.rs`**:
  - Command Tauri `wake_agent(app, agent, text, auto_open)` dengan validasi nama agent terhadap `AGENTS`.
  - Cooldown per agent (10 detik) memakai `Mutex<HashMap<String, Instant>>` agar burst pesan tidak memicu pengiriman ganda berturut-turut.
  - String prompt di-escape dengan `serde_json::to_string` sebelum disisipkan ke skrip JS.
- **`app/ui/index.html`**:
  - Saat event WebSocket `message.created` (dengan `recipients`) atau `task.created` (dengan `assignee`) masuk, bila toggle `autoWake` aktif (default `false` sampai pengguna mengaktifkan) app memanggil `invoke("wake_agent", ...)`.

## Known Limits & Verifikasi Berikutnya

- Verifikasi build Rust (`cargo check` / `cargo test`) harus dijalankan di host build yang memiliki toolchain Rust/Tauri.
- Selector tombol kirim dan kartu approval di `scripts/` diadaptasi dari pola `muse-workspace` dan perlu uji langsung terhadap UI `muse.ai` aktif.
