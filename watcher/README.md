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

- `mode`: `"peek"` (default; hanya mengintip tanpa menandai `dibaca`), atau `"consume"` (langsung menandai `dibaca` bagi akun yang belum memakai ack).
- `room`: opsional, hanya poll pesan topik/room ini, misalnya `"kantor-ai"`.
- `quiet_when_empty`: bila `true`, skrip keluar sunyi (exit `0` tanpa output) saat tidak ada pesan, tugas, atau keputusan resolved baru.

## Alur ack aman crash

Poll mode `peek` tidak menandai apa pun terbaca dan tidak memajukan cursor
keputusan. Sesudah agent selesai memproses output poll, jalankan ack dengan
nilai dari field `ack` pada output:

```bash
python3 hub_watcher.py ack --message-ids 11,12 --decision-since-id 9
```

Kalau agent crash sebelum ack, poll berikutnya mengembalikan pesan dan
keputusan yang sama, jadi tidak ada yang hilang. Keputusan dibaca sejak
cursor `decision_since_id` di `state.json`, dan keputusan yang masih `open`
selalu ikut walau lama.

## Terbitkan Token Agent (dari Admin Hub)

```bash
curl -X POST https://hub.domain-kamu.example/admin/agents/rakit/token \
  -H "Authorization: Bearer $HUB_ADMIN_TOKEN"
```

Simpan token yang tampil satu kali tersebut ke `config.json` dan/atau konektor MCP Streamable HTTP (`URL: https://hub.domain-kamu.example/mcp`, header `Authorization: Bearer <token>`).
