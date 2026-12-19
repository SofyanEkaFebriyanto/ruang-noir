#!/usr/bin/env python3
"""Watcher Hybrid agent ke hub Ruang Noir. Polling per menit via cron.

Konfigurasi dari file JSON di samping script:
- hub_url: URL hub (wajib)
- token: token rahasia milik agent (wajib)
- mode: "peek" (default, tidak menandai pesan dibaca) atau
        "consume" (langsung tandai dibaca untuk akun tanpa ack)
- room: opsional, hanya poll pesan topik/room ini
- quiet_when_empty: bool (default false; bila true, tidak mencetak apa-apa
  saat tidak ada pesan, tugas, atau keputusan resolved baru)

Alur aman crash (mode peek):
1. `hub_watcher.py`           poll tanpa menandai apa pun terbaca dan tanpa
                              memajukan cursor keputusan.
2. Agent memproses output.
3. `hub_watcher.py ack --message-ids 1,2 --decision-since-id N`
                              menandai pesan selesai dan memajukan cursor.
Kalau agent crash di langkah 2, poll berikutnya mengembalikan pesan dan
keputusan yang sama. Nilai untuk ack ada di field "ack" pada output poll.

Token tidak pernah ditulis di repo atau chat.
"""
import argparse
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


def load_json(path, default):
    try:
        with open(path) as f:
            return json.load(f)
    except (OSError, ValueError):
        return default


def save_state(state_path, state):
    with open(state_path, "w") as f:
        json.dump(state, f)


def run(config_path=CONFIG, state_path=STATE):
    with open(config_path) as f:
        cfg = json.load(f)
    mode = cfg.get("mode", "peek")
    if mode not in ("peek", "consume"):
        raise ValueError(f"mode tidak valid: {mode}")
    prev_state = load_json(state_path, {})
    cursor = int(prev_state.get("decision_since_id", 0) or 0)
    query = {"mode": mode, "decision_since_id": cursor}
    if cfg.get("room"):
        query["room"] = cfg["room"]
    data = call(cfg, "GET", "/agent/poll?" + urllib.parse.urlencode(query))
    messages = data.get("messages", [])
    pending_tasks = data.get("pending_tasks", [])
    decisions = data.get("decisions", [])
    resolved_tasks = data.get("resolved_tasks", [])
    next_decision_id = int(data.get("next_decision_id", cursor) or cursor)

    # Cursor keputusan TIDAK maju di sini. Ia hanya maju lewat ack sesudah
    # agent selesai memproses, supaya crash tidak menghilangkan keputusan.
    state = {
        "last_poll_at": int(time.time()),
        "mode": mode,
        "pending_messages": len(messages),
        "pending_tasks": len(pending_tasks),
        "decision_since_id": cursor,
        "next_decision_id": next_decision_id,
    }
    save_state(state_path, state)

    resolved_decisions = [d for d in decisions if d.get("status") == "resolved"]
    open_decisions = [d for d in decisions if d.get("status") == "open"]
    has_work = bool(messages or pending_tasks or resolved_decisions)
    if cfg.get("quiet_when_empty", False) and not has_work:
        return 0

    print(
        json.dumps(
            {
                "has_work": has_work,
                "messages": messages,
                "pending_tasks": pending_tasks,
                "open_decisions": open_decisions,
                "resolved_decisions": resolved_decisions,
                "resolved_tasks": resolved_tasks,
                "next_decision_id": next_decision_id,
                "ack": {
                    "message_ids": [m["id"] for m in messages if "id" in m],
                    "decision_since_id": next_decision_id,
                },
            },
            ensure_ascii=False,
        )
    )
    return 0


def ack(message_ids, decision_since_id=None, config_path=CONFIG, state_path=STATE):
    with open(config_path) as f:
        cfg = json.load(f)
    result = call(cfg, "POST", "/agent/ack", {"message_ids": list(message_ids)})
    state = load_json(state_path, {})
    if decision_since_id is not None:
        state["decision_since_id"] = max(
            int(state.get("decision_since_id", 0) or 0), int(decision_since_id)
        )
    state["last_ack_at"] = int(time.time())
    save_state(state_path, state)
    print(json.dumps({"ack": result, "decision_since_id": state.get("decision_since_id", 0)}))
    return 0



def build_agent_ws_url(hub_url, token, last_message_id=0):
    base = hub_url.rstrip("/")
    if base.startswith("https://"):
        base = "wss://" + base[len("https://"):]
    elif base.startswith("http://"):
        base = "ws://" + base[len("http://"):]
    qs = urllib.parse.urlencode({"token": token, "last_message_id": int(last_message_id or 0)})
    return f"{base}/agent/ws?{qs}"


def listen(config_path=CONFIG, state_path=STATE, fallback_interval=15):
    """Realtime listener via /agent/ws dengan fallback ke /agent/poll."""
    with open(config_path) as f:
        cfg = json.load(f)
    try:
        import asyncio
        import websockets
    except ImportError:
        sys.stderr.write("websockets tidak terpasang, fallback ke polling /agent/poll\n")
        while True:
            try:
                run(config_path=config_path, state_path=state_path)
            except Exception as exc:
                sys.stderr.write(f"poll error: {exc}\n")
            time.sleep(fallback_interval)

    async def _loop():
        while True:
            prev_state = load_json(state_path, {})
            last_id = int(prev_state.get("last_message_id", 0) or 0)
            url = build_agent_ws_url(cfg["hub_url"], cfg["token"], last_id)
            try:
                async with websockets.connect(url) as ws:
                    async for raw in ws:
                        print(raw, flush=True)
                        try:
                            evt = json.loads(raw)
                            msg = evt.get("message") or {}
                            if isinstance(msg.get("id"), int) and msg["id"] > last_id:
                                last_id = msg["id"]
                                prev_state["last_message_id"] = last_id
                                prev_state["last_ws_at"] = int(time.time())
                                save_state(state_path, prev_state)
                        except ValueError:
                            pass
            except Exception as exc:
                sys.stderr.write(f"agent/ws disconnected: {exc}; fallback poll\n")
                try:
                    run(config_path=config_path, state_path=state_path)
                except Exception as p_exc:
                    sys.stderr.write(f"poll error: {p_exc}\n")
                await asyncio.sleep(min(fallback_interval, 5))

    try:
        asyncio.run(_loop())
    except KeyboardInterrupt:
        return 0
    return 0


def main(argv=None):
    parser = argparse.ArgumentParser(description="Watcher hub Ruang Noir")
    sub = parser.add_subparsers(dest="command")
    ack_parser = sub.add_parser("ack", help="tandai pesan selesai diproses")
    ack_parser.add_argument("--message-ids", default="", help="daftar id pisah koma")
    ack_parser.add_argument("--decision-since-id", type=int, default=None)
    listen_parser = sub.add_parser("listen", help="dengarkan /agent/ws secara realtime (fallback poll)")
    listen_parser.add_argument("--interval", type=int, default=15, help="interval fallback poll (detik)")
    args = parser.parse_args(argv)
    if args.command == "ack":
        ids = [int(x) for x in args.message_ids.split(",") if x.strip()]
        return ack(ids, decision_since_id=args.decision_since_id)
    if args.command == "listen":
        return listen(fallback_interval=args.interval)
    return run()


if __name__ == "__main__":
    sys.exit(main())
