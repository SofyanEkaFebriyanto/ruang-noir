#!/usr/bin/env python3
"""Watcher Hybrid agent ke hub Ruang Noir. Polling per menit via cron.

Konfigurasi dari file JSON di samping script:
- hub_url: URL hub (wajib)
- token: token rahasia milik agent (wajib)
- mode: "peek" (default, tidak menandai pesan dibaca agar MCP ambil_pesan_baru yang membaca)
        atau "consume" (langsung tandai dibaca untuk akun tanpa MCP)
- quiet_when_empty: bool (default false; bila true, tidak mencetak apa-apa saat inbox & tugas kosong)

Token tidak pernah ditulis di repo atau chat.
"""
import json
import os
import sys
import time
import urllib.parse
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
CONFIG = os.path.join(HERE, "config.json")
STATE = os.path.join(HERE, "state.json")


def call(cfg, method, path, body=None):
    req = urllib.request.Request(
        cfg["hub_url"].rstrip("/") + path,
        method=method,
        data=json.dumps(body).encode() if body is not None else None,
        headers={
            "Authorization": "Bearer " + cfg["token"],
            "Content-Type": "application/json",
            "User-Agent": "Mozilla/5.0 (X11; Linux x86_64) RuangNoirWatcher/2.0",
        },
    )
    with urllib.request.urlopen(req, timeout=20) as res:
        return json.loads(res.read().decode())


def run(config_path=CONFIG, state_path=STATE):
    with open(config_path) as f:
        cfg = json.load(f)
    mode = cfg.get("mode", "peek")
    if mode not in ("peek", "consume"):
        raise ValueError(f"mode tidak valid: {mode}")
    query = urllib.parse.urlencode({"mode": mode})
    data = call(cfg, "GET", f"/agent/poll?{query}")
    messages = data.get("messages", [])
    pending_tasks = data.get("pending_tasks", [])
    decisions = data.get("decisions", [])
    resolved_tasks = data.get("resolved_tasks", [])

    state = {
        "last_poll_at": int(time.time()),
        "mode": mode,
        "pending_messages": len(messages),
        "pending_tasks": len(pending_tasks),
    }
    with open(state_path, "w") as f:
        json.dump(state, f)

    has_work = bool(messages or pending_tasks)
    if cfg.get("quiet_when_empty", False) and not has_work:
        return 0

    resolved_decisions = [d for d in decisions if d.get("status") == "resolved"]
    print(
        json.dumps(
            {
                "has_work": has_work,
                "messages": messages,
                "pending_tasks": pending_tasks,
                "resolved_decisions": resolved_decisions,
                "resolved_tasks": resolved_tasks,
            },
            ensure_ascii=False,
        )
    )
    return 0


def main():
    return run()


if __name__ == "__main__":
    sys.exit(main())
