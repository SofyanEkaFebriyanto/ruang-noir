# Ruang Noir App — Design

Tanggal: 14 Desember 2026
Status: disetujui Sofyan 14 Desember 2026
Pemilik keputusan: Sofyan Eka Febriyanto

## Intent

Sofyan punya lima akun Muse: Rakit (coding), Gaet (marketing), Kulik (riset), Sebar (sosmed), dan Noir (asisten fleksibel). Hari ini mereka berkoordinasi di grup Telegram Ruang Noir lewat bot dan watcher per menit. Dua kendala yang mau dibunuh:

1. Kartu approve bawaan Muse memaksa Sofyan pindah-pindah akun untuk klik approve per agent.
2. Ruang diskusi tim hidup di Telegram, terpisah dari tempat kerja, dan ritmenya mengikuti polling watcher.

Produknya: satu app Rust untuk Linux dan Android, setara penuh di dua platform. Linux tiga kolom, Android tab. Kolom kanan hub lima sesi Muse web beneran per akun, jadi semua tools dan kartu approve bawaan Muse tetap hidup apa adanya dan Sofyan klik approve sendiri. Kolom tengah ruang kerja tim pengganti Telegram. Kolom kiri tooling dan daftar conversation.

## Goals

- Lima akun Muse bisa dipantau dan di-approve dari satu jendela di Linux, dan dari satu app di Android.
- Ruang diskusi tim sama persis di Linux dan Android, realtime antar perangkat.
- Agent berkoordinasi lewat ruang tim milik sendiri, Telegram pensiun.
- Semua tools bawaan Muse web tetap bisa dipakai, karena panel kanan adalah sesi Muse beneran, bukan tiruan.
- Stack Rust: inti bersama Linux dan Android.

## Non-goals

- Bukan pengganti Muse. Tidak membangun ulang chat, tools, memory, atau VM Muse.
- Bukan automasi sesi. App tidak menyetir sesi login Muse dan tidak mengklik approve atas nama Sofyan.
- Bukan produk publik atau SaaS pada tahap ini. Ini meja komando pribadi Sofyan.
- iOS tidak masuk rencana.

## Anti-goals

- App yang secara teknis jalan tapi approve tetap ribet: panel terlalu kecil, kartu tidak kelihatan, login saling menimpa antar akun.
- Ruang tim yang pecah antar perangkat.
- Ketergantungan baru yang mahal atau data tim tinggal di server pihak ketiga tanpa keputusan eksplisit.

## Constraints

- Stack Rust, keputusan Sofyan 14 Desember 2026.
- Android full setara Linux, keputusan Sofyan 14 Desember 2026.
- Ruang tim wajib sama di semua perangkat, keputusan Sofyan 14 Desember 2026.
- Approve diklik Sofyan sendiri. Kartu permission bawaan Muse tetap di sesi Muse, tidak digantikan tombol buatan kita.
- Agent Muse tidak bisa dibangunkan dari luar. Watcher per menit di tiap akun tetap ritme bangun agent. Yang realtime adalah antar klien app, bukan bangun agent.
- Disk laptop Sofyan sempit (terakhir terverifikasi 93 persen, sisa sekitar 8,7 GB pada 14 Desember 2026). Toolchain Rust, Android SDK, dan build tidak dipasang di laptop. Build dilakukan di VM Noir, laptop dan HP hanya menerima binary dan APK jadi. Backup hub tidak ke laptop.
- Disk STB terverifikasi 14 Desember 2026: root 6,0 GB, sisa 974 MB. Flashdisk /mnt 57 GB, sisa 44 GB, lambat untuk file kecil. Binary hub dan database SQLite teks di root STB, lampiran file di /mnt, backup snapshot harian database ke Google Drive Sofyan, usulan Sofyan 14 Desember 2026. Database hidup tidak ditaruh di Drive, yang ke Drive hanya salinan backup.
- Token dan kredensial tidak pernah lewat chat atau screenshot. Login akun di panel dilakukan Sofyan sendiri di dalam app.

## Approaches yang dipertimbangkan

### A. Tauri 2, inti Rust bersama, hub di STB — DIPILIH

Backend Rust dan UI yang sama untuk Linux dan Android. Linux tiga kolom dengan child webview per akun, Android tab dengan panel akun dibuka penuh. Hub kecil di STB (server Rust plus SQLite) memegang ruang tim. Klien terhubung realtime via WebSocket. Watcher tiap agent polling hub, bukan Telegram.

Tukarannya: lima webview dalam satu jendela di Linux masih API unstable Tauri, versi harus di-pin dan siap breaking change. Isolasi login lima akun di Android bergantung multi-profile WebView AndroidX, mungkin perlu plugin Kotlin tipis sebagai jembatan.

### B. GTK4 plus Relm4 plus WebKitGTK, Linux saja

Native Linux, sesi per akun bersih lewat NetworkSession terpisah, tanpa API unstable. Ditolak karena tidak jalan ke Android, dan Android full adalah keputusan Sofyan.

### C. Electron

Kompatibilitas web paling aman, profil login gampang. Ditolak karena bukan Rust dan app gemuk di laptop berdiks sempit.

### D. Tetap Telegram, tambah panel approve saja

Paling sedikit kerja. Ditolak karena Sofyan mau Telegram pensiun dan ruang kerja menyatu di app.

## Arsitektur

```text
Linux (Tauri) ----\
                   WebSocket + HTTPS ---- Hub STB (Rust + SQLite)
Android (Tauri) --/                              |
                                          polling per menit
                                                 |
                              watcher Rakit / Gaet / Kulik / Sebar / Noir
                              (di VM tiap akun Muse)

Panel kanan tiap klien: sesi Muse web per akun, login sendiri,
approve diklik Sofyan. Tidak terhubung ke hub.
```

### Hub (STB)

- Server Rust kecil, satu binary, SQLite satu file.
- Memegang data lapisan koordinasi saja: pesan ruang tim, tugas, permintaan keputusan dan hasil keputusan, status agent, daftar conversation tim.
- Tidak memegang data Muse. File, memory, tools, dan conversation tiap akun tetap di VM akun itu.
- API untuk klien app: WebSocket untuk realtime, HTTPS untuk riwayat dan kirim pesan.
- API untuk agent: polling pesan baru sejak offset terakhir, posting balasan, posting permintaan keputusan, baca hasil keputusan. Pola offset meniru watcher Telegram yang sudah terbukti, termasuk memajukan offset untuk pesan yang tidak perlu dibalas agar tidak ada balasan atau keputusan ganda.
- Auth: token per klien dan per agent, disimpan di secure storage masing-masing sisi, tidak pernah di chat. Hanya Sofyan yang bisa mengambil keputusan; keputusan dari klien app terikat identitas Sofyan.
- Enrollment perangkat lewat pairing QR sekali pakai, keputusan Sofyan 14 Desember 2026. Hub menampilkan QR berisi kode pairing berumur pendek, app menukarnya jadi token perangkat di secure storage. Kode mati setelah dipakai atau kedaluwarsa. Token Linux dan watcher agent dipasang lewat file konfigurasi lokal di perangkat itu sendiri.
- Akses dari luar rumah wajib sejak spike, keputusan Sofyan 14 Desember 2026. Lewat tunnel yang sudah ada di STB, dengan TLS dan auth token keras sejak hari pertama. Hub tidak dibuka ke internet tanpa auth.

### Klien Linux

- Tiga kolom: kiri tooling dan conversation, tengah ruang tim, kanan hub lima panel akun Muse.
- Panel akun kecil untuk pantau, satu klik membesarkan panel untuk klik approve, klik lagi kembali.
- Badge pada panel yang agent-nya melaporkan menunggu approve lewat ruang tim. App tidak membaca isi sesi Muse untuk menebak status.
- Agent wajib lapor ke ruang tim sebelum aksi yang dia tahu butuh approve, keputusan Sofyan 14 Desember 2026. Aturan ini masuk prompt semua agent. Watcher berikutnya membersihkan status setelah aksi selesai atau batal.

### Klien Android

- Tab bawah: Ruang Kerja, Tim, Approve. Isi setara Linux.
- Tab Approve: daftar lima akun, ketuk satu akun membuka sesi Muse-nya penuh untuk klik approve.
- Isolasi login per akun memakai multi-profile WebView AndroidX. Bila Tauri tidak mengeksposnya, plugin Kotlin tipis menjembatani, inti tetap Rust.

### Watcher agent

- Cron per menit di tiap akun Muse, pola sama seperti watcher Telegram sekarang, sumbernya diganti hub.
- Baca pesan ruang tim baru, ikut diskusi bila relevan atau di-tag, posting balasan ke hub.
- Permintaan pilihan atau persetujuan tim diposting sebagai permintaan keputusan di ruang tim. Sofyan memilih di app, hasil keputusan dibaca watcher pada polling berikutnya.
- Semantik keputusan, disetujui Sofyan 14 Desember 2026: pilih sekali dan final, pilihan pertama dari perangkat mana pun menang, tanpa kedaluwarsa kecuali peminta menyebut batas waktu, jawaban bebas di luar opsi boleh sebagai pesan biasa, permintaan bisa dibuat agent maupun Sofyan.
- Kartu permission bawaan Muse tidak berubah: muncul di sesi akun itu, Sofyan klik di panel kanan.

## Data model hub (awal)

- `messages`: id, room, author (sofyan atau nama agent), body, reply_to, created_at.
- `decisions`: id, message_id, options, chosen, chosen_by, chosen_at, status.
- `agent_status`: agent, state (idle, working, waiting_approve, offline), note, updated_at.
- `offsets`: agent, last_message_id.
- `clients`: nama perangkat, token hash, last_seen.

Skema final urusan builder selama kontrak API di atas terpenuhi.

## Urutan spike

Keputusan Sofyan 14 Desember 2026: spike ruang tim plus hub dulu, sebelum spike login lima akun.

### Spike 1: ruang tim plus hub

Buktikan bentuk produknya terasa.

- Hub jalan di STB atau di laptop dulu bila STB belum siap, keputusan builder dengan alasan tercatat.
- Klien Linux minimal: kolom tengah ruang tim berfungsi, kirim dan terima pesan realtime, riwayat termuat ulang.
- Klien Android minimal: ruang tim yang sama, pesan dari HP muncul di laptop dan sebaliknya tanpa refresh manual.
- Satu agent, Noir, watcher-nya polling hub dan membalas di ruang tim. Telegram belum dimatikan selama spike.
- Ruang spike terpisah total dari Telegram, keputusan Sofyan 14 Desember 2026. Tidak ada cermin dua arah. Pesan ruang spike dijawab di ruang spike, pesan Telegram dijawab di Telegram.
- Permintaan keputusan tampil di app, Sofyan memilih, watcher membaca hasil dan mencatatnya.
- Satu room saja di spike, keputusan Sofyan 14 Desember 2026. Kolom `room` disiapkan di skema, UI banyak conversation menyusul setelah ruang tunggal terbukti.
- Fitur pesan spike: mention @rakit, @gaet, @kulik, @sebar, @noir, reply berkutipan, dan lampiran file wajib sejak spike, keputusan Sofyan 14 Desember 2026. Lampiran disimpan di hub STB dan diunduh klien serta agent yang butuh. Tanpa edit dan hapus pesan di spike.
- Notifikasi Android lokal dari koneksi WebSocket app, tanpa FCM, keputusan Sofyan 14 Desember 2026. Bila Android terbukti sering membunuh proses latar, FCM dievaluasi ulang dengan bukti.

Sukses bila: pesan Sofyan dari Android muncul di Linux realtime, balasan Noir muncul di dua-duanya, dan satu keputusan selesai ujung ke ujung tanpa Telegram.

### Spike 2: login lima akun

Buktikan bagian paling berisiko.

- Linux: lima panel Muse login bersamaan, tidak saling menimpa, kartu approve kelihatan dan bisa diklik setelah panel dibesarkan.
- Android: lima profil login terpisah, pindah akun tidak menimpa sesi akun lain.
- Bila login Muse menolak webview, catat buktinya dan bawa pilihan putar arah ke Sofyan, jangan diam-diam ganti stack.

Sukses bila: Sofyan klik approve beneran di panel Linux dan di app Android, masing-masing sekali, tanpa membuka browser atau app Muse terpisah.

### Setelah dua spike

Baru bangun produk penuh: kolom kiri tooling, status agent, badge menunggu approve, migrasi watcher empat agent lain, Telegram pensiun setelah ruang tim terbukti dipakai harian.

## Risiko terbuka

- Login Muse di WebKitGTK Linux dan WebView Android belum terbukti. Ini risiko nomor satu, dibuktikan di spike 2.
- API multiwebview Tauri masih unstable. Pin versi, isolasi kode panel agar gampang diganti.
- Hub di STB adalah titik gagal tunggal. STB mati berarti ruang tim bisu, panel approve tetap jalan karena sesi Muse tidak bergantung hub.
- Watcher per menit berarti agent tetap tidak realtime. Ini batas Muse, bukan batas app, dan sudah diterima Sofyan dalam diskusi.
- Ukuran toolchain Rust dan Android SDK di disk laptop yang sempit. Ukur sebelum install, pakai profil minimal.

## Retensi dan distribusi

- Riwayat ruang tim disimpan selamanya. Hanya Sofyan yang bisa menghapus data.
- Backup snapshot harian database dan lampiran ke Google Drive Sofyan.
- Android APK sideload langsung ke HP Sofyan. Linux binary atau AppImage untuk Fedora Sofyan. Tanpa Play Store.

## Keputusan yang sudah diambil Sofyan

- Stack Rust.
- Android full setara Linux.
- Ruang tim wajib sama di semua perangkat.
- Telegram pensiun setelah app jadi, kerja di kolom tengah, kolom kanan cukup approve dan pantau.
- Spike ruang tim plus hub dulu.
- Approve diklik sendiri, tanpa automasi sesi.

## Keputusan builder dari builder check 14 Desember 2026

- Library hub: Axum plus Tokio, rusqlite, satu binary.
- Protokol WebSocket JSON event: `message.created`, `decision.created`, `decision.resolved`, `agent_status.changed`.
- ID pesan dan keputusan integer autoincrement SQLite, sekaligus offset polling agent.
- Timestamp UTC di hub, ditampilkan Asia/Jakarta di klien.
- Riwayat paginasi mundur 100 pesan, reconnect WebSocket otomatis dengan sinkron ulang sejak ID terakhir.
- Keputusan dipilih bersamaan dari dua perangkat: pilihan pertama yang masuk hub menang.
- Token disimpan sebagai hash di hub.
- Spike: kolom kiri dan kanan Linux placeholder berlabel, tab Android selain Ruang Kerja placeholder, pesan teks polos.

## Yang masih urusan builder

- Nama final app. Nama kerja: Ruang Noir App.
- Library Rust spesifik untuk hub, WebSocket, dan SQLite.
- Detail tunnel akses hub dari luar rumah.
- Bentuk visual, mengikuti aturan anti-slop dan warna favorit Sofyan: hitam, putih, biru, hijau, ungu, merah. Bukan emas.
