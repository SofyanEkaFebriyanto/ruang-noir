# Ruang Noir App V2: Papan Tugas & Routing UX (Design)

Tanggal: 16 Desember 2026
Status: disetujui Sofyan per bagian pada 16 Desember 2026 (scope, rumah board, interaksi board, filter, kesegaran, arah visual, struktur)
Branch kerja: `feat/app-v2-board-routing` (bertumpuk di atas `feat/hub-v2-multi-agent`, PR #1)
Referensi:
- `docs/superpowers/specs/2026-12-15-hub-v2-isolation-mcp-design.md` (Sub-proyek 2)
- `docs/superpowers/specs/2026-12-14-ruang-noir-app-design.md`

---

## Ringkasan Keputusan (terkunci)

1. **Satu siklus penuh**: Papan Tugas dan Routing UX dikerjakan sekaligus dalam satu spec dan satu rencana implementasi.
2. **View utama berganti**: nav memilih Ruang tim atau Papan tugas; area tengah berganti isi. Panel Muse tidak berubah perilakunya.
3. **Board read-mostly**: list + filter + detail + approve/reject owner. Tanpa form buat tugas, tanpa kanban drag.
4. **Filter Ruang tim**: chips penerima (Semua, @semua, Owner, 6 agent) menyaring berdasarkan field `recipients` pesan.
5. **Kesegaran board**: event WebSocket + polling cadangan 15 detik saat board terlihat + tombol refresh manual.
6. **Arah visual diganti total**: terang editorial bersih untuk seluruh app, bukan hanya board.
7. **Aksen**: biru tegas dipertahankan. **Tipografi**: sans sistem untuk isi, serif sistem untuk judul.
8. **Struktur**: evolusi satu file `app/ui/index.html` in-place. Tanpa memecah file, tanpa build step, tanpa perubahan backend.

Design Read: *operate tool untuk satu operator ahli (meja komando pribadi), bahasa terang editorial bersih, dial ENERGY 1 / RHYTHM 1 / MOTION 1.* Presisi dan konsistensi di atas ekspresi. Motion hanya feedback hover dan tekan yang singkat.

---

## 1. Konteks dan Kendala

- UI adalah satu file `app/ui/index.html` (453 baris) tanpa build step: disajikan hub dari `include_str!` pada `GET /` dan oleh Tauri sebagai `frontendDist`. Semua perubahan Sub-proyek 2 hidup di file ini kecuali disebut lain.
- Token UI adalah token pairing milik owner (`rn_token` di localStorage). Semua endpoint yang dibutuhkan sudah ada dan mengizinkan Owner: `GET /tasks`, `POST /tasks/{id}/approve`, `POST /tasks/{id}/reject`, `GET /audit`, `GET /messages`, `POST /messages`, `POST /decisions/{id}/choose`, WebSocket `/ws`.
- **Tanpa perubahan backend di sub-proyek ini.** Bila saat implementasi ditemukan field yang tidak terkirim payload yang ada, baris UI yang bergantung padanya dihilangkan, bukan menambah endpoint.
- Fakta API yang diverifikasi dari kode Hub V2:
  - `TaskRecord` (`hub/src/tasks.rs`): `id, code, title, detail, created_by, assignee, scope, status, deadline, result_url, reason, history, approval_decision_id, created_at, updated_at`.
  - `history` adalah array entri `{"from", "to", "by", "at", "note"?}` (`append_history` di `hub/src/core.rs`).
  - `GET /tasks` menerima query `status` dan `assignee` (untuk Owner, assignee dari query; untuk Agent dipaksa miliknya). Respons `{"tasks": [...]}`.
  - `GET /audit` menerima query `limit` (default 50) dan `actor`. Respons `{"audit": [...]}`. Tidak ada filter per target di server.
  - Event WebSocket dipancarkan hub untuk `task.created` dan `task.updated` dari jalur REST maupun MCP, ditambah `decision.created` dan `decision.resolved` yang sudah ditangani UI sekarang.
  - `ChatMessage.recipients` adalah array label server: nama agent, `"semua"`, atau `"owner"`. Pesan pra-V2 yang dimigrasi membawa `recipients` kosong.
- Panel Muse Tauri (`open_panel`, `close_panels`, `reload_panel`, toolbar panel) di luar scope perilaku: hanya ikut reskin visual toolbarnya. Jalur pemanggilannya tidak diubah.

## 2. Arah Visual dan Token

### 2.1 Token warna terang editorial

`:root` lama diganti total. Nilai awal berikut adalah titik berangkat implementasi; setiap pasangan teks wajib **diukur** dengan contrast checker antislop (script `contrast-check.py` pada skill `antislop-human`) sebelum dinyatakan lolos, dan disesuaikan bila gagal. Target: teks normal ≥ 4.5:1, teks besar ≥ 3:1, batas komponen non-teks ≥ 3:1.

| Token | Nilai awal | Peran |
|---|---|---|
| `--bg` | `#faf9f7` | Latar halaman warm white |
| `--panel` | `#ffffff` | Permukaan utama (kolom, kartu, composer) |
| `--panel2` | `#f3f1ec` | Permukaan sekunder (hover, chips tidak aktif) |
| `--line` | `#ddd8cf` | Hairline semua sisi, bukan garis pinggir satu sisi |
| `--text` | `#171512` | Teks utama |
| `--muted` | `#5d5952` | Teks sekunder (wajib lolos AA, diukur) |
| `--accent` | `#2563eb` | Satu-satunya aksen: tombol primer, fokus, link, border aktif |
| `--danger` | `#b91c1c` | Aksi destruktif (Tolak), teks error |

Warna identitas agent digelapkan untuk teks di latar terang dan dipakai hanya untuk identitas agent (nama author, badge penerima, titik identitas di daftar agent, kartu tugas assignee):

| Agent | Token awal |
|---|---|
| rakit | `#1d4ed8` |
| gaet | `#b91c1c` |
| kulik | `#7e22ce` |
| sebar | `#15803d` |
| noir | `#171512` (sama dengan tinta) |
| rancang | `#c2410c` |

Aturan pakai:

- Satu aksen (biru) untuk aksi primer dan fokus. Warna agent tidak pernah dipakai untuk tombol aksi umum.
- Status tidak pernah hanya warna: selalu disertai label teks.
- Hairline penuh di semua sisi untuk kartu dan panel. Dilarang garis warna satu sisi.
- Radius bertingkat seperti sekarang (input 10px, kartu 12px, chips/badge mengikuti bentuk fungsionalnya). Tidak semua elemen pill.
- Tanpa bayangan melayang di semua permukaan; panel Muse tetap terpisah lewat posisi dan latarnya.

### 2.2 Tipografi

- Isi dan kontrol: stack sans sistem yang ada sekarang (`ui-sans-system, system-ui, "Segoe UI", Roboto, sans-serif`).
- Judul view dan judul halaman (`h1`, `h2` utama): serif sistem (`Georgia, "Times New Roman", serif`) untuk rasa editorial. Judul tetap kecil dan fungsional (bukan display raksasa), karena ini operate tool.
- Angka dan kode tugas memakai `tabular-nums` agar kolom metadata stabil.

### 2.3 Motion

- Transisi hanya properti spesifik (bukan `all`), durasi ≤ 200ms, easing ease-out kuat.
- Tombol memberi feedback tekan `scale(0.97)`.
- Semua transform mati di `prefers-reduced-motion: reduce`; perubahan warna dan opacity yang membantu pemahaman boleh tetap.
- Tidak ada animasi masuk berantai, tidak ada loop tanpa henti.

## 3. Struktur View dan Navigasi

### 3.1 Navigasi

- Nav kiri desktop menjadi dua item aktif: **Ruang tim** dan **Papan tugas**. Item `Conversation, menyusul` dihapus karena menunjuk ke tujuan yang tidak ada. Item `Tooling, menyusul` digantikan Papan tugas.
- Papan tugas membawa badge jumlah tugas berstatus `menunggu_persetujuan` (dihitung dari data board, diperbarui mengikuti kesegaran Bagian 4.5). Badge hanya tampil bila jumlah > 0.
- Tab bawah mobile (≤860px) menjadi: **Tugas | Ruang tim | Approve**. Label `Tooling` diganti `Tugas` karena tujuannya sekarang board yang sebenarnya.
- Perpindahan view memakai atribut `hidden` pada dua kontainer di area tengah; status scroll dan isi chat dipertahankan saat kembali.

### 3.2 Layout

- Grid desktop tetap `240px | minmax(0,1fr) | 300px`. Kolom kanan Hub Muse tidak berubah fungsi.
- Di dalam view Papan Tugas pada viewport ≥1100px: daftar tugas (±320px) dan detail berdampingan. Di bawah lebar itu: satu kolom, detail menggantikan daftar dengan tombol kembali.
- Panel Muse terbuka: perilaku layout sekarang (`body.panel-open`) dipertahankan persis; board ikut menyusut di ruang yang sama seperti chat sekarang.
- Mobile ≤860px: tab Tugas menampilkan board full-screen dalam area tengah; tab Approve tetap menampilkan kolom Hub Muse seperti sekarang.
- Tidak ada overflow horizontal pada lebar mana pun yang diverifikasi di Bagian 7, termasuk 320px. Baris chips boleh scroll horizontal secara lokal, halaman tidak.

### 3.3 Semantik dokumen

Reskin sekaligus memperbaiki struktur dokumen yang ada: satu `h1` (judul app), judul view, judul kolom samping, dan judul layar pairing menjadi `h2`, landmark `nav` dan `aside` diberi nama (`aria-label`), urutan heading tanpa loncatan level. Kontainer yang `hidden` tidak masuk accessibility tree karena CSS `[hidden]` yang ada memaksanya `display:none`.

## 4. Papan Tugas

### 4.1 Pemuatan dan filter

- Data dimuat dari `GET /tasks` dengan query `status` dan `assignee` sesuai chips aktif. Penyaringan dilakukan server.
- Chips status: Semua, Baru, Diambil, Dikerjakan, Menunggu persetujuan, Selesai, Terblokir, Ditolak. Chips assignee: Semua agent, Noir, Rakit, Gaet, Kulik, Sebar, Rancang.
- Chips adalah `button` dengan `aria-pressed`, satu aktif per baris, terjangkau keyboard, barisnya bisa di-scroll horizontal di layar sempit.
- Mengganti filter memuat ulang daftar dan membersihkan pilihan detail.

### 4.2 Kartu tugas (item daftar)

Setiap kartu menampilkan: kode tugas (tabular-nums), judul, chip status berlabel teks, nama assignee dengan warna identitasnya sebagai teks, dan waktu `updated_at` terformat. Kartu berstatus `menunggu_persetujuan` mendapat border aksen penuh dan chip status yang menonjol. Seluruh kartu adalah satu `button` (atau elemen yang dapat difokuskan) agar dapat dibuka lewat keyboard.

### 4.3 Detail tugas

Panel detail menampilkan, dalam urutan kepentingan keputusan owner:

1. Judul, kode, dan chip status.
2. Grid meta: assignee (nama + peran), dibuat oleh, wilayah (`scope`), deadline (atau teks "tanpa deadline"), waktu dibuat dan diubah (`id-ID`).
3. Isi `detail` apa adanya (pre-wrap).
4. Tautan hasil bila `result_url` ada (tautan nyata, dibuka di tab baru).
5. Alasan bila `reason` ada.
6. Bila `approval_decision_id` ada, baris meta "Keputusan terkait #<id>" tanpa tautan (kartu keputusan hidup di Ruang tim; statusnya tidak ditebak UI karena tidak ada endpoint daftar keputusan untuk owner).
7. **Riwayat transisi** dari `history`: setiap entri sebagai baris (status tujuan, oleh siapa, waktu, catatan bila ada).
8. **Audit terkait**: dari `GET /audit?limit=50`, difilter di UI untuk `target_type == "task"` dan `target_id` sama dengan kode tugas ini, dengan label bahwa daftar ini adalah audit terakhir yang tercatat. Riwayat pada butir 7 tetap menjadi jejak lengkap per tugas.

### 4.4 Aksi owner

- Aksi hanya muncul bila status tugas adalah `menunggu_persetujuan`.
- **Setujui**: `POST /tasks/{code}/approve`, menunggu respons server, lalu me-refresh daftar dan detail. Tanpa optimistik.
- **Tolak**: membuka form inline di panel detail (textarea alasan dengan label terlihat, tombol Kirim tolakan dan Batal). Alasan kosong ditolak di UI dengan pesan teks inline sebelum request; server juga menolak kosong.
- **Setujui** memakai token aksen (biru). **Tolak** memakai token danger untuk teks dan bordernya. Keduanya ≥44px tinggi.
- Respons konflik (409, tugas sudah berubah oleh jalur lain) menampilkan pesan teks bahwa tugas sudah berubah dan memuat ulang data.
- Untuk status lain tidak ada tombol aksi. Tidak ada kontrol mati.

### 4.5 Kesegaran

- Muat saat view Papan Tugas pertama dibuka.
- Event WebSocket `task.created`, `task.updated`, `decision.created`, `decision.resolved` memicu refresh daftar (dan detail bila tugas yang terbuka berubah).
- Polling cadangan `GET /tasks` tiap 15 detik hanya selama view board aktif dan dokumen terlihat, mengikuti pola polling pesan yang ada.
- Tombol Refresh manual di header board dengan keadaan loading.
- Kegagalan refresh berkala tidak mengosongkan data yang sudah tampil: daftar lama dipertahankan dan baris error kecil ditampilkan di dekat Refresh. Kegagalan muat pertama menampilkan state error penuh dengan tombol coba lagi.

### 4.6 Badge dan notifikasi

- Badge nav Papan Tugas dihitung dari request khusus `GET /tasks?status=menunggu_persetujuan` pada setiap siklus muat/refresh board (panjang array respons), bukan dari daftar terfilter yang sedang tampil.
- Notifikasi browser tidak bertambah jenisnya: jalur kartu keputusan di Ruang tim (yang sudah memberi notifikasi) tetap menjadi jalur notifikasi keputusan. Board tidak memancarkan Web Notification baru.

### 4.7 State board

- **Loading**: teks "Memuat tugas…" yang terlihat (bukan spinner kosong), `aria-live` seperlunya.
- **Kosong karena filter**: teks yang menyebut sebab dan tindakan berikutnya, misalnya tidak ada tugas berstatus ini untuk agent ini, ubah filter atau buat tugas lewat Ruang tim.
- **Kosong karena belum ada tugas sama sekali**: teks yang mengarahkan membuat tugas pertama lewat Ruang tim.
- **Error**: penyebab dalam bahasa pengguna (hub tidak terjangkau / sesi tidak valid) dan tombol coba lagi.

## 5. Routing UX Ruang Tim

### 5.1 Chips filter penerima

- Baris chips di bawah header Ruang tim: Semua, @semua, Owner, Noir, Rakit, Gaet, Kulik, Sebar, Rancang. Satu aktif, `aria-pressed`, reset ke Semua pada setiap pemuatan halaman.
- Penyaringan memakai `recipients` tiap pesan:
  - Semua: semua pesan.
  - Chip agent tertentu: `recipients` memuat `semua` **atau** memuat id agent itu.
  - Chip @semua: `recipients` memuat `semua`.
  - Chip Owner: `recipients` memuat `owner`.
- Pesan tersembunyi disembunyikan dengan atribut `hidden` pada elemen pesannya, bukan dirender ulang. Pesan baru yang masuk saat filter aktif langsung mengikuti filter yang sama.
- Bila tidak ada pesan yang cocok dengan filter aktif, tampil teks kosong khusus filter (berbeda dari state ruang kosong).
- Filter tidak mengubah kemampuan membalas pesan yang terlihat.

### 5.2 Badge penerima dan warna author

- Baris meta setiap pesan kini menampilkan badge penerima berteks: `→ @rakit`, `→ @rakit @rancang`, `→ @semua`, atau `→ owner`, dengan nama agent memakai warna identitasnya sebagai teks.
- Pesan yang `recipients`-nya kosong (data pra-V2) tidak diberi badge. UI tidak mengarang penerima.
- Nama author agent memakai token warna identitasnya yang tergelapkan; nama sofyan memakai tinta biasa. Warna selalu didampingi teks (nama dan badge), tidak pernah menjadi satu-satunya pembawa arti.

### 5.3 Autocomplete @mention

- Muncul saat mengetik `@` pada awal kata: karakter sebelum `@` adalah awal teks atau non-alfanumerik, meniru aturan parse server supaya alamat email tidak memicu.
- Isi daftar: `@semua` ditambah 6 agent (id, nama tampil, peran). Tersaring berdasarkan substring id dan nama, tidak peka huruf besar kecil.
- Keyboard: `ArrowDown`/`ArrowUp` berpindah, `Enter` atau `Tab` memilih, `Escape` menutup tanpa memilih. Pola listbox pada textarea (`aria-expanded`, `aria-controls`, `aria-activedescendant`), fokus tetap di textarea.
- Klik dan sentuh memilih item; setiap baris ≥44px.
- Memilih item mengganti token parsial dengan `@id ` (dengan spasi) dan mengembalikan kursor tepat setelahnya.
- `Escape` saat daftar autocomplete terbuka menutup daftar saja dan tidak menjalankan handler `Escape` global penutup panel Muse.

### 5.4 Kebersihan pengiriman

- Field `author` dihapus dari body `POST /messages` di fungsi kirim UI (identitas selalu dari token di server). Perilaku balas/quote, lampiran, dan upload tidak berubah.

## 6. Aksesibilitas dan State Lintas View

- Semua kontrol adalah elemen native (`button`, `input`, `textarea`, `a[href]`). Tidak ada `div` klikable.
- Kursor pointer untuk kontrol aktif dari base CSS; kontrol disabled memakai atribut `disabled` asli.
- Fokus keyboard selalu terlihat (outline biru yang sudah ada, kontrasnya diukur sebagai bagian Bagian 7).
- Setiap field punya label terlihat; tombol ikon (`panelReload`, `panelClose`, tombol kembali detail) punya `aria-label` atau teks terlihat.
- Keadaan hover, aktif (`scale(.97)`), dan disabled harus dapat dibedakan tanpa warna saja.
- State loading, kosong, dan error hadir di setiap view yang menampilkan data (Ruang tim mempertahankan state yang ada; Papan Tugas mengikuti Bagian 4.7; detail dan form tolak mengikuti Bagian 4.4).
- Teks harus dapat diperbesar 200% tanpa terpotong; composer dan form tidak tertutup keyboard virtual di mobile (posisi composer mengikuti viewport yang ada, diverifikasi di Bagian 7).

## 7. Verifikasi (bagian dari kriteria selesai)

1. **Kontras terukur**: setiap pasangan teks/latar dan batas kontrol diukur dengan `contrast-check.py` milik skill `antislop-human`; hasil angka dilaporkan apa adanya di laporan implementasi. Pasangan yang gagal disesuaikan tokennya lalu diukur ulang. Tidak ada klaim AA tanpa angka.
2. **Responsif**: tanpa overflow horizontal dan tanpa elemen bertabrakan pada lebar 320, 390, 768, 1024, 1280, 1440, termasuk keadaan panel Muse terbuka dan tertutup. Spot-check zoom teks 200%.
3. **Click-through tercatat**: setiap kontrol baru dijalankan terhadap hub sungguhan (atau hub lokal): nav berpindah view, chips status/assignee menyaring, kartu membuka detail, Setujui mengubah status, Tolak tanpa alasan ditolak inline, Tolak dengan alasan mengubah status, konflik 409 menampilkan pesan dan refresh, tombol Refresh, filter penerima termasuk kasus kosong, autocomplete via ketik, panah keyboard, Enter/Tab, Escape, dan klik. Hasilnya dilaporkan per kontrol, bukan klaim umum.
4. **Sintaks JS**: script di dalam HTML lolos pemeriksaan sintaks (misalnya diekstrak dan di-parse Node) tanpa error.
5. **Tidak regresi**: chat, WebSocket reconnect, polling pesan, lampiran, pairing, panel Muse (inspeksi kode: jalur `invoke` tidak berubah selain reskin toolbar), dan test Python watcher yang sudah ada tetap hijau.
6. **Gate antislop**: Delivery Gate dilaporkan PASS/FAIL per blok di laporan akhir implementasi (mode DURING sesi ini). Item gagal diperbaiki sebelum selesai dinyatakan.

## 8. Di Luar Scope

- Form buat tugas baru di board.
- Kanban atau drag-and-drop perubahan status.
- Endpoint atau perubahan backend apa pun di `hub/` dan `watcher/`.
- Multi-room atau view Conversation terpisah.
- UI rotasi token agent atau manajemen pairing di dalam app (pairing perangkat tetap seperti sekarang).
- Toggle tema. Tema terang tunggal ini yang shipped harus berfungsi penuh.
- Edit atau hapus pesan.
- Panel Muse: perilaku dan IPC Tauri-nya tidak diubah.

## 9. Kriteria Selesai

- Seluruh Bagian 3 sampai 6 terimplementasi di `app/ui/index.html` dan dapat dioperasikan dari landing awal sampai aksi owner selesai.
- Bagian 7 lulus dengan bukti yang dilaporkan (angka kontras, daftar lebar, daftar click-through).
- Tidak ada kontrol mati, tidak ada nav ke tujuan yang tidak ada, tidak ada teks tanpa sumber (semua angka di UI berasal dari data hub).
- Commit di branch `feat/app-v2-board-routing` dengan pesan yang menyebut cakupan. Branch ini bertumpuk di atas `feat/hub-v2-multi-agent`; penggabungan final mengikuti gate `cargo test` VM Noir pada PR #1.
