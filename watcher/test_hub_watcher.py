import io
import json
import os
import tempfile
import threading
import unittest
from contextlib import redirect_stdout
from http.server import BaseHTTPRequestHandler, HTTPServer

import hub_watcher


class FakeHubHandler(BaseHTTPRequestHandler):
    requests = []
    payload = {}

    def do_GET(self):
        FakeHubHandler.requests.append((self.path, self.headers.get("Authorization")))
        body = json.dumps(FakeHubHandler.payload).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, format, *args):
        return


class HubWatcherTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.server = HTTPServer(("127.0.0.1", 0), FakeHubHandler)
        cls.port = cls.server.server_address[1]
        cls.thread = threading.Thread(target=cls.server.serve_forever, daemon=True)
        cls.thread.start()

    @classmethod
    def tearDownClass(cls):
        cls.server.shutdown()
        cls.server.server_close()

    def setUp(self):
        FakeHubHandler.requests = []
        FakeHubHandler.payload = {
            "messages": [],
            "pending_tasks": [],
            "decisions": [],
            "resolved_tasks": [],
        }

    def run_watcher(self, cfg_extra=None):
        with tempfile.TemporaryDirectory() as tmp:
            cfg_path = os.path.join(tmp, "config.json")
            state_path = os.path.join(tmp, "state.json")
            cfg = {"hub_url": f"http://127.0.0.1:{self.port}", "token": "rn_rakit_abc"}
            if cfg_extra:
                cfg.update(cfg_extra)
            with open(cfg_path, "w") as f:
                json.dump(cfg, f)
            buf = io.StringIO()
            with redirect_stdout(buf):
                code = hub_watcher.run(config_path=cfg_path, state_path=state_path)
            with open(state_path) as f:
                state = json.load(f)
            return code, buf.getvalue(), state

    def test_defaults_to_peek_mode_and_quiet_when_empty(self):
        code, out, state = self.run_watcher({"quiet_when_empty": True})
        self.assertEqual(code, 0)
        self.assertEqual(out, "")
        self.assertEqual(FakeHubHandler.requests, [("/agent/poll?mode=peek", "Bearer rn_rakit_abc")])
        self.assertEqual(state["pending_messages"], 0)
        self.assertEqual(state["pending_tasks"], 0)

    def test_outputs_messages_and_pending_tasks_when_has_work(self):
        FakeHubHandler.payload = {
            "messages": [{"id": 7, "author": "sofyan", "body": "@rakit cek log"}],
            "pending_tasks": [{"id": 1, "code": "RK-001", "status": "baru"}],
            "decisions": [{"id": 3, "status": "resolved", "chosen": "Setujui"}],
            "resolved_tasks": [{"id": 2, "code": "RK-000", "status": "selesai"}],
        }
        code, out, state = self.run_watcher({"mode": "consume", "quiet_when_empty": True})
        self.assertEqual(code, 0)
        self.assertEqual(FakeHubHandler.requests[0][0], "/agent/poll?mode=consume")
        parsed = json.loads(out)
        self.assertTrue(parsed["has_work"])
        self.assertEqual(len(parsed["messages"]), 1)
        self.assertEqual(len(parsed["pending_tasks"]), 1)
        self.assertEqual(len(parsed["resolved_decisions"]), 1)
        self.assertEqual(len(parsed["resolved_tasks"]), 1)
        self.assertEqual(state["pending_tasks"], 1)


if __name__ == "__main__":
    unittest.main()
