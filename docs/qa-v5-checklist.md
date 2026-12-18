# QA Checklist: Ruang Noir v5 (`1ca8569`)

Gunakan checklist ini saat smoke test sebelum rilis produksi di **Linux (Tauri)** dan **Android**.

## 1. Hub & API
- [ ] `GET /health` mengembalikan `200 ok`.
- [ ] Tabel SQLite baru otomatis terbuat saat startup: `workspace_skills`, `workspace_prompts`, `workspace_crons`, `workspace_accounts`.
- [ ] `GET /workspace/snapshot` tanpa token mengembalikan `401`.
- [ ] `cargo test --manifest-path hub/Cargo.toml --test workspace` lulus 4/4.

## 2. Shell v5 & Navigasi (Desktop Linux)
- [ ] Icon rail `60px` tampil di kiri dengan monogram `RN`, tombol `Ruang tim`, `Papan tugas` + badge `#boardBadge`, `Workspace`, `Hub & Admin`, `Tim Agent`, dan switcher tema `T / G / S`.
- [ ] Panel kanan `Tim Agent` default tertutup di desktop, terbuka saat klik **Tim** di header atau ikon `Tim Agent` di rail (`body.agents-open`).
- [ ] `Ctrl+K` membuka `#quickPalette` tanpa animasi, `ArrowUp`/`ArrowDown` pindah pilihan, `Enter` menjalankan aksi, `Esc` menutup.
- [ ] Tema `Terang` dan `Gelap` tersimpan di `localStorage` (`rn_theme`) dan kontras teks/tombol tetap terbaca.

## 3. File Tray PR #6 & Lightbox
- [ ] Drag file ke ruang chat menampilkan `#dropOverlay`.
- [ ] File `> 25 MB` menampilkan error inline `#attError`.
- [ ] Saat tray aktif, tombol `Kirim` composer utama nonaktif netral sehingga hanya `Kirim lampiran` yang menjadi aksi primer.
- [ ] Upload progress bar bergerak lalu pesan muncul di stream.
- [ ] Klik gambar lampiran membuka `#imgLightbox` (`Esc` atau klik scrim menutup dan mengembalikan fokus).

## 4. Hub & Admin + Workspace
- [ ] Modal **Hub & Admin** menampilkan status `/health`, dapat membuat kode pairing 5 menit (`POST /pairing/codes`), dan menampilkan daftar agent (`GET /admin/agents`).
- [ ] Tab **Workspace** dapat menambah & menghapus **Skills**, **Prompt cepat** (tombol `Pakai` mengisi composer), **Jadwal Cron** (toggle Aktif/Jeda), dan **Akun & Kuota**.
- [ ] Cron uji dengan ekspresi `* * * * *` mengirim `[cron: ...]` ke ruang `tim` maksimal satu kali per menit.

## 5. Android Mobile (`360px`, `390px`, `412px`)
- [ ] Tidak ada horizontal overflow (`scrollWidth <= innerWidth`).
- [ ] Tap target kontrol utama minimal `44px`.
- [ ] Tab bawah (`Tugas`, `Ruang tim`, `Persetujuan`, `Workspace`) berpindah mulus dan tidak ketutup gesture bar (`env(safe-area-inset-bottom)`).
