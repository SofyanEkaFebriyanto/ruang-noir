# Deploy & Release Runbook: Ruang Noir v5

## 1. Gate otomatis sebelum rilis
```bash
git checkout main && git pull origin main
python3 app/tests/contrast_gate.py
python3 app/tests/ui_app_v2_test.py
cargo test --manifest-path hub/Cargo.toml --test workspace
```

## 2. Rebuild & restart Hub
1. Backup file SQLite Hub terlebih dahulu (`hub/deploy/backup.sh` atau salin `hub.db` saat layanan berhenti).
2. Build binary rilis:
   ```bash
   cargo build --release --manifest-path hub/Cargo.toml
   ```
3. Restart layanan Hub (systemd atau container). Saat startup, `init_and_migrate` otomatis membuat tabel `workspace_skills`, `workspace_prompts`, `workspace_crons`, dan `workspace_accounts`, lalu menjalankan `spawn_cron_runner` (tick tiap 30 detik).
4. Verifikasi:
   ```bash
   curl -fsS http://127.0.0.1:8097/health
   ```
   Pastikan output `ok`.

## 3. Build Desktop Linux (Tauri)
```bash
cd app && cargo tauri build
```
Artefak paket Linux tersedia di `app/src-tauri/target/release/bundle/`.

## 4. Build Android (Tauri Mobile)
```bash
cd app && cargo tauri android build
```
Install APK ke perangkat uji, pairing ulang bila diperlukan menggunakan kode dari modal **Hub & Admin**, lalu jalankan bagian Android pada `docs/qa-v5-checklist.md`.

## 5. Rollback cepat
- Kembalikan binary Hub sebelumnya dan file backup `hub.db` bila terjadi kendala startup.
- Tabel `workspace_*` bersifat aditif sehingga tidak merusak schema V2 sebelumnya.
