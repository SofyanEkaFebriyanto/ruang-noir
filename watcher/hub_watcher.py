#!/usr/bin/env python3
"""Watcher Noir ke hub Ruang Noir. Polling per menit via cron.

Konfigurasi dari file JSON di samping script: hub_url, token, agent.
Token tidak pernah ditulis di repo atau chat.
"""
import json
import os
import sys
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
            "User-Agent": "Mozilla/5.0 (X11; Linux x86_64) RuangNoirWatcher/1.0",
        },
    )
    with urllib.request.urlopen(req, timeout=20) as res:
        return json.loads(res.read().decode())


def main():
    with open(CONFIG) as f:
        cfg = json.load(f)
    agent = cfg.get("agent", "noir")
    data = call(cfg, "GET", f"/agent/poll?agent={agent}")
    messages = data.get("messages", [])
    decisions = data.get("decisions", [])
    state = {"last_poll_messages": len(messages)}
    with open(STATE, "w") as f:
        json.dump(state, f)
    # Keluaran untuk agent yang menjalankan watcher: pesan baru yang
    # menyebut agent ini atau dari sofyan, plus keputusan yang sudah dipilih.
    relevant = [
        m for m in messages
        if f"@{agent}" in m["body"] or m["author"] == "sofyan"
    ]
    resolved = [d for d in decisions if d["status"] == "resolved"]
    print(json.dumps({"messages": relevant, "resolved_decisions": resolved}, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())
