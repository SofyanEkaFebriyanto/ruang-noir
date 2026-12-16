# Watcher Hybrid Ruang Noir

Skrip `hub_watcher.py` memeriksa antrean pesan & tugas baru untuk satu akun agent tanpa membakar kuota LLM ketika inbox kosong.

## Konfigurasi (`watcher/config.json`)

Buat `config.json` di samping `hub_watcher.py` (diabaikan git):

```json
{
  "hub_url": "https://hub.domain-kamu.example",
  "token": "rn_<agent_id>_<token_dari_admin>",
  "mode": "peek",
  "quiet_when_empty": true
}
```

- `mode`: `"peek"` (default; hanya mengintip tanpa menandai `dibaca`, dipakai bersama konektor MCP `/mcp` agar agent mengambil sendiri via `ambil_pesan_baru`), atau `"consume"` (langsung menandai `dibaca` bagi akun yang belum memakai MCP).
- `quiet_when_empty`: bila `true`, skrip keluar sunyi (exit `0` tanpa output) saat `messages` dan `pending_tasks` kosong.

## Terbitkan Token Agent (dari Admin Hub)

```bash
curl -X POST https://hub.domain-kamu.example/admin/agents/rakit/token \
  -H "Authorization: Bearer $HUB_ADMIN_TOKEN"
```

Simpan token yang tampil satu kali tersebut ke `config.json` dan/atau konektor MCP Streamable HTTP (`URL: https://hub.domain-kamu.example/mcp`, header `Authorization: Bearer <token>`).
