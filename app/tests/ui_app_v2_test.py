import json, pathlib, threading, unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlparse, parse_qs
from playwright.sync_api import sync_playwright

INDEX = pathlib.Path(__file__).resolve().parent.parent / "ui" / "index.html"

def sample_task(code, title, assignee, status, **kw):
    t = {"id": abs(hash(code)) % 10000, "code": code, "title": title,
         "detail": "Detail " + code, "created_by": "sofyan", "assignee": assignee,
         "scope": "coding", "status": status, "deadline": None,
         "result_url": None, "reason": None, "history": [],
         "approval_decision_id": None, "created_at": 1768000000,
         "updated_at": 1768100000}
    t.update(kw); return t

def default_state():
    return {
        "messages": [{"id": 1, "room": "tim", "author": "sofyan",
                      "body": "Halo tim", "reply_to": None, "attachment_id": None,
                      "recipients": [], "created_at": 1768000000}],
        "tasks": [
            sample_task("RK-001", "Perbaiki login", "rakit", "baru"),
            sample_task("RK-002", "Selesaikan API", "rakit", "menunggu_persetujuan",
                        result_url="https://example.com/hasil",
                        approval_decision_id=7,
                        history=[{"from": "diambil", "to": "dikerjakan", "by": "rakit", "at": 1768050000},
                                 {"from": "dikerjakan", "to": "menunggu_persetujuan", "by": "rakit", "at": 1768060000, "note": "selesai"}]),
            sample_task("GT-001", "Copy landing", "gaet", "dikerjakan"),
            sample_task("NR-001", "Ringkasan harian", "noir", "selesai"),
        ],
        "audit": [
            {"id": 3, "actor_id": "sofyan", "action": "task.approved", "target_type": "task",
             "target_id": "RK-002", "detail": {}, "created_at": 1768070000},
            {"id": 2, "actor_id": "noir", "action": "task.scope_rejected", "target_type": "task",
             "target_id": "RK-001", "detail": {}, "created_at": 1768065000},
            {"id": 1, "actor_id": "sofyan", "action": "agent.token_rotated", "target_type": "agent",
             "target_id": "rakit", "detail": {}, "created_at": 1768055000},
        ],
        "posted_messages": [], "approvals": [], "rejects": [],
        "uploads": [], "fail_upload": False, "slow_upload": False,
        "fail_download": False,
        "fail_tasks": False, "approve_conflict": False,
    }

class StubHandler(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def _json(self, obj, code=200):
        body = json.dumps(obj).encode()
        self.send_response(code); self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body))); self.end_headers(); self.wfile.write(body)
    def _body(self):
        n = int(self.headers.get("Content-Length") or 0)
        return json.loads(self.rfile.read(n) or b"{}") if n else {}
    def do_GET(self):
        u = urlparse(self.path); q = parse_qs(u.query); st = self.server.state
        if u.path == "/":
            body = INDEX.read_bytes()
            self.send_response(200); self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body))); self.end_headers(); self.wfile.write(body)
        elif u.path == "/messages":
            since = int(q.get("since_id", ["0"])[0])
            self._json({"messages": [m for m in st["messages"] if m["id"] > since]})
        elif u.path == "/tasks":
            if st["fail_tasks"]: return self._json({"error": "stub gagal"}, 500)
            tasks = st["tasks"]
            if q.get("status"): tasks = [t for t in tasks if t["status"] == q["status"][0]]
            if q.get("assignee"): tasks = [t for t in tasks if t["assignee"] == q["assignee"][0]]
            self._json({"tasks": tasks})
        elif u.path == "/audit":
            self._json({"audit": st["audit"]})
        elif u.path.startswith("/attachments/"):
            if st["fail_download"]: return self._json({"error": "hilang"}, 404)
            import base64
            png = base64.b64decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8Xw8AAwMCAO+ip1sAAAAASUVORK5CYII=")
            self.send_response(200); self.send_header("Content-Type", "image/png")
            self.send_header("Content-Length", str(len(png))); self.end_headers(); self.wfile.write(png)
        elif u.path == "/rooms":
            rooms = {}
            for m in st["messages"]:
                r = m.get("room") or "tim"
                rooms[r] = rooms.get(r, 0) + 1
            self._json({"rooms": [{"room": r, "message_count": n,
                                   "last_message_id": 0} for r, n in rooms.items()]})
        else: self._json({"error": "tidak ditemukan"}, 404)
    def do_POST(self):
        u = urlparse(self.path); st = self.server.state
        if u.path == "/attachments":
            n = int(self.headers.get("Content-Length") or 0)
            raw = self.rfile.read(n)
            if st["slow_upload"]:
                import time; time.sleep(1.2)
            if st["fail_upload"]: return self._json({"error": "gagal"}, 500)
            import re
            m = re.search(rb'filename="([^"]*)"', raw)
            name = m.group(1).decode() if m else "file"
            st["uploads"].append({"filename": name, "bytes": len(raw)})
            return self._json({"id": 77, "filename": name, "size": len(raw)})
        body = self._body()
        if u.path == "/messages":
            st["posted_messages"].append(body); return self._json({"id": 999})
        parts = u.path.strip("/").split("/")
        if len(parts) == 3 and parts[0] == "tasks":
            task = next((t for t in st["tasks"] if t["code"] == parts[1]), None)
            if task is None: return self._json({"error": "tugas tidak ditemukan"}, 404)
            if parts[2] == "approve":
                if st["approve_conflict"]: return self._json({"error": "konflik"}, 409)
                if task["status"] != "menunggu_persetujuan":
                    return self._json({"error": "status tidak menunggu"}, 409)
                task["status"] = "selesai"; st["approvals"].append(task["code"])
                return self._json(task)
            if parts[2] == "reject":
                if not (body.get("reason") or "").strip():
                    return self._json({"error": "alasan wajib"}, 400)
                task["status"] = "ditolak"; task["reason"] = body["reason"]
                st["rejects"].append({"code": task["code"], "reason": body["reason"]})
                return self._json(task)
        if len(parts) == 3 and parts[0] == "decisions" and parts[2] == "choose":
            return self._json({"id": int(parts[1]), "status": "resolved"})
        return self._json({"error": "tidak ditemukan"}, 404)

class UiAppV2Tests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.server = ThreadingHTTPServer(("127.0.0.1", 0), StubHandler)
        cls.base = f"http://127.0.0.1:{cls.server.server_address[1]}"
        threading.Thread(target=cls.server.serve_forever, daemon=True).start()
        cls.browser = sync_playwright().start().chromium.launch()
    @classmethod
    def tearDownClass(cls):
        cls.browser.close(); cls.server.shutdown()
    def setUp(self):
        self.server.state = default_state()
        self.ctx = self.browser.new_context(viewport={"width": 1280, "height": 800})
        self.ctx.add_init_script(f"localStorage.setItem('rn_hub', {self.base!r}); localStorage.setItem('rn_token', 'test-token')")
        self.page = self.ctx.new_page()
        self.ws_errors = []
        self.page.on("console", lambda msg: self.ws_errors.append(msg.text) if "WebSocket" in msg.text else None)
        self.page.goto(self.base + "/")
        self.page.wait_for_selector("#app:not([hidden])")
    def tearDown(self): self.ctx.close()

    def test_nav_switches_views_desktop(self):
        self.page.click("#navBoardBtn")
        self.page.wait_for_selector("#boardView:not([hidden])")
        assert self.page.is_hidden("#roomView")
        self.page.click("#navRoomBtn")
        self.page.wait_for_selector("#roomView:not([hidden])")
        assert self.page.is_hidden("#boardView")

    def test_mobile_tab_tugas_shows_board(self):
        self.page.set_viewport_size({"width": 390, "height": 800})
        self.page.click("[data-tab-btn='tooling']")
        self.page.wait_for_selector("#boardView:not([hidden])")
        label = self.page.text_content("[data-tab-btn='tooling']")
        assert label.strip() == "Tugas", label

    def _open_board(self):
        if self.page.is_visible("#navBoardBtn"):
            self.page.click("#navBoardBtn")
        else:
            self.page.click("[data-tab-btn='tooling']")
        self.page.wait_for_selector("#boardView:not([hidden])")

    def test_board_lists_tasks_and_badge(self):
        self._open_board()
        self.page.wait_for_selector(".task-card")
        cards = self.page.query_selector_all(".task-card")
        assert len(cards) == 4, len(cards)
        assert "RK-002" in cards[1].inner_text()
        badge = self.page.text_content("#boardBadge")
        assert badge.strip() == "1", badge

    def test_status_chip_filters_server_side(self):
        self._open_board()
        self.page.wait_for_selector(".task-card")
        self.page.click("#statusChips button[data-value='menunggu_persetujuan']")
        self.page.wait_for_selector(".task-card")
        self.page.wait_for_timeout(300)
        cards = self.page.query_selector_all(".task-card")
        assert len(cards) == 1 and "RK-002" in cards[0].inner_text(), [c.inner_text() for c in cards]

    def test_assignee_chip_filters(self):
        self._open_board()
        self.page.wait_for_selector(".task-card")
        self.page.click("#assigneeChips button[data-value='gaet']")
        self.page.wait_for_timeout(300)
        cards = self.page.query_selector_all(".task-card")
        assert len(cards) == 1 and "GT-001" in cards[0].inner_text()

    def test_empty_filter_state(self):
        self._open_board()
        self.page.click("#statusChips button[data-value='ditolak']")
        self.page.wait_for_selector("#boardEmpty:not([hidden])")
        assert "ditolak" in self.page.text_content("#boardEmpty").lower()

    def test_initial_load_error_state(self):
        self.server.state["fail_tasks"] = True
        self._open_board()
        self.page.wait_for_selector("#boardError:not([hidden])")
        self.server.state["fail_tasks"] = False
        self.page.click("#retryTasksBtn")
        self.page.wait_for_selector(".task-card")

    def test_detail_shows_meta_history_and_audit(self):
        self._open_board()
        self.page.wait_for_selector(".task-card")
        self.page.click("#statusChips button[data-value='menunggu_persetujuan']")
        self.page.wait_for_selector(".task-card")
        self.page.click(".task-card")
        self.page.wait_for_selector("#taskDetail .task-title")
        self.page.wait_for_function("document.querySelector('#taskAudit').textContent.includes('disetujui')")
        text = self.page.text_content("#taskDetail")
        assert "Selesaikan API" in text and "RK-002" in text
        assert "rakit" in text.lower() or "Rakit" in text
        assert "Keputusan terkait" in text and "#7" in text
        assert "Menunggu persetujuan" in text
        assert "Tugas disetujui" in text
        assert "scope" not in text.lower().split("audit terakhir terkait")[1]
        assert "https://example.com/hasil" in text
        assert "Dikerjakan oleh Rakit" in text  # entri riwayat

    def test_detail_result_link_and_approval_line(self):
        self._open_board()
        self.page.wait_for_selector(".task-card")
        self.page.click("#statusChips button[data-value='menunggu_persetujuan']")
        self.page.wait_for_selector(".task-card")
        self.page.click(".task-card")
        self.page.wait_for_selector("#taskDetail a[href='https://example.com/hasil']")

    def test_back_button_mobile_returns_to_list(self):
        self.page.set_viewport_size({"width": 390, "height": 800})
        self._open_board()
        self.page.wait_for_selector(".task-card")
        self.page.click(".task-card")
        self.page.wait_for_selector("#taskDetailWrap:not([hidden])")
        self.page.click("#backToListBtn")
        self.page.wait_for_selector("#taskList:not([hidden])")
        assert self.page.is_hidden("#taskDetailWrap")

    def _open_waiting_detail(self):
        self._open_board()
        self.page.wait_for_selector(".task-card")
        self.page.click("#statusChips button[data-value='menunggu_persetujuan']")
        self.page.wait_for_selector(".task-card")
        self.page.click(".task-card")
        self.page.wait_for_selector("#approveTaskBtn")

    def test_approve_flow_updates_status_and_badge(self):
        self._open_waiting_detail()
        self.page.click("#approveTaskBtn")
        self.page.wait_for_selector("#taskDetail .status-chip[data-status='selesai']")
        assert self.server.state["approvals"] == ["RK-002"]
        self.page.wait_for_timeout(300)
        assert self.page.is_hidden("#boardBadge") or self.page.text_content("#boardBadge").strip() == "0"

    def test_reject_requires_reason_inline(self):
        self._open_waiting_detail()
        self.page.click("#rejectTaskBtn")
        self.page.wait_for_selector("#rejectForm:not([hidden])")
        self.page.click("#confirmRejectBtn")
        self.page.wait_for_selector("#rejectError:not([hidden])")
        assert self.server.state["rejects"] == []

    def test_reject_with_reason_persists(self):
        self._open_waiting_detail()
        self.page.click("#rejectTaskBtn")
        self.page.fill("#rejectReason", "Hasil belum sesuai brief")
        self.page.click("#confirmRejectBtn")
        self.page.wait_for_selector("#taskDetail .status-chip[data-status='ditolak']")
        assert self.server.state["rejects"][0]["reason"] == "Hasil belum sesuai brief"
        assert "Hasil belum sesuai brief" in self.page.text_content("#taskDetail")

    def test_conflict_409_refreshes_and_shows_message(self):
        self.server.state["approve_conflict"] = True
        self._open_waiting_detail()
        self.page.click("#approveTaskBtn")
        self.page.wait_for_selector("#taskActionError:not([hidden])")
        assert "sudah berubah" in self.page.text_content("#taskActionError")

    def test_ws_event_refreshes_board(self):
        self._open_board()
        self.page.wait_for_selector(".task-card")
        self.server.state["tasks"][0]["status"] = "diambil"
        self.page.evaluate("handleEvent({type:'task.updated', task:{code:'RK-001'}})")
        self.page.wait_for_selector(".task-card .status-chip[data-status='diambil']")

    def _reload_with_messages(self, messages):
        self.server.state["messages"] = messages
        self.page.goto(self.base + "/")
        self.page.wait_for_selector("#app:not([hidden])")
        self.page.wait_for_selector(".msg")

    def _msg(self, id, author, body, recipients, room="tim"):
        return {"id": id, "room": room, "author": author, "body": body,
                "reply_to": None, "attachment_id": None,
                "recipients": recipients, "created_at": 1768000000 + id}

    def test_recipient_badges_and_legacy_no_badge(self):
        self._reload_with_messages([
            self._msg(1, "sofyan", "untuk rakit", ["rakit"]),
            self._msg(2, "sofyan", "untuk semua", ["semua"]),
            self._msg(3, "noir", "laporan ke owner", ["owner"]),
            self._msg(4, "sofyan", "pesan lama", []),
        ])
        text = self.page.text_content("#messages")
        assert "@rakit" in text and "@semua" in text and "owner" in text
        badges = self.page.query_selector_all(".msg .recipients")
        assert len(badges) == 3, len(badges)  # pesan legacy tanpa badge

    def test_filter_agent_includes_broadcast(self):
        self._reload_with_messages([
            self._msg(1, "sofyan", "untuk rakit", ["rakit"]),
            self._msg(2, "sofyan", "untuk semua", ["semua"]),
            self._msg(3, "noir", "laporan ke owner", ["owner"]),
        ])
        self.page.click("#recipientChips button[data-value='rakit']")
        self.page.wait_for_timeout(200)
        visible = [el.inner_text() for el in self.page.query_selector_all(".msg") if el.is_visible()]
        joined = " ".join(visible)
        assert "untuk rakit" in joined and "untuk semua" in joined
        assert "laporan ke owner" not in joined

    def test_filter_semua_and_owner(self):
        self._reload_with_messages([
            self._msg(1, "sofyan", "broadcast", ["semua"]),
            self._msg(2, "noir", "ke owner", ["owner"]),
            self._msg(3, "sofyan", "ke rakit", ["rakit"]),
        ])
        self.page.click("#recipientChips button[data-value='semua']")
        self.page.wait_for_timeout(200)
        visible = " ".join(el.inner_text() for el in self.page.query_selector_all(".msg") if el.is_visible())
        assert "broadcast" in visible and "ke rakit" not in visible
        self.page.click("#recipientChips button[data-value='owner']")
        self.page.wait_for_timeout(200)
        visible = " ".join(el.inner_text() for el in self.page.query_selector_all(".msg") if el.is_visible())
        assert "ke owner" in visible and "broadcast" not in visible

    def test_empty_recipient_filter_state(self):
        self._reload_with_messages([self._msg(1, "sofyan", "hanya rakit", ["rakit"])])
        self.page.click("#recipientChips button[data-value='owner']")
        self.page.wait_for_selector("#filterEmpty:not([hidden])")

    def test_send_body_has_no_author(self):
        self.page.fill("#input", "tes routing")
        self.page.click("#sendBtn")
        self.page.wait_for_timeout(300)
        sent = self.server.state["posted_messages"]
        assert sent and "author" not in sent[-1], sent
        assert sent[-1].get("body") == "tes routing"

    def test_autocomplete_opens_and_enter_inserts(self):
        self.page.click("#input")
        self.page.type("#input", "halo @ra")
        self.page.wait_for_selector("#mentionMenu:not([hidden])")
        self.page.keyboard.press("Enter")
        self.page.wait_for_timeout(100)
        assert self.page.input_value("#input") == "halo @rakit "

    def test_autocomplete_not_triggered_by_email(self):
        self.page.click("#input")
        self.page.type("#input", "sofyan@kon")
        self.page.wait_for_timeout(200)
        assert self.page.is_hidden("#mentionMenu")

    def test_autocomplete_arrows_and_tab(self):
        self.page.click("#input")
        self.page.type("#input", "@se")
        self.page.wait_for_selector("#mentionMenu:not([hidden])")
        opts = [o.text_content() for o in self.page.query_selector_all("#mentionMenu li")]
        assert any("@sebar" in(o) for o in opts)
        self.page.keyboard.press("Tab")
        self.page.wait_for_timeout(100)
        assert self.page.input_value("#input") == "@semua "

    def test_autocomplete_escape_closes_only_menu(self):
        self.page.click("#input")
        self.page.type("#input", "halo @ra")
        self.page.wait_for_selector("#mentionMenu:not([hidden])")
        self.page.keyboard.press("Escape")
        self.page.wait_for_timeout(100)
        assert self.page.is_hidden("#mentionMenu")
        assert self.page.input_value("#input") == "halo @ra"

    def test_autocomplete_click_selects(self):
        self.page.click("#input")
        self.page.type("#input", "pesan @ku")
        self.page.wait_for_selector("#mentionMenu li#mention-opt-kulik")
        self.page.click("#mentionMenu li#mention-opt-kulik")
        assert self.page.input_value("#input") == "pesan @kulik "

    def test_no_horizontal_overflow_widths(self):
        for w in [320, 390, 768, 1024, 1280, 1440]:
            self.page.set_viewport_size({"width": w, "height": 900})
            self._open_board()
            over_board = self.page.evaluate("document.documentElement.scrollWidth <= document.documentElement.clientWidth + 1")
            assert over_board, f"overflow horizontal di lebar {w} (view board)"
            if self.page.is_visible("#navRoomBtn"):
                self.page.click("#navRoomBtn")
            else:
                self.page.click("[data-tab-btn='ruang']")
            self.page.wait_for_selector("#roomView:not([hidden])")
            over_room = self.page.evaluate("document.documentElement.scrollWidth <= document.documentElement.clientWidth + 1")
            assert over_room, f"overflow horizontal di lebar {w} (view ruang)"

    def test_reduced_motion_disables_transitions(self):
        self.page.emulate_media(reduced_motion="reduce")
        dur = self.page.evaluate("getComputedStyle(document.querySelector('#sendBtn')).transitionDuration")
        assert dur in ("0s", "0.01ms", "0s, 0s, 0s"), dur

    def test_status_chips_wrap_and_badge_neutral(self):
        self._open_board()
        self.page.wait_for_selector(".task-card")
        for sel in ("#statusChips", "#assigneeChips"):
            wrap = self.page.evaluate(f"getComputedStyle(document.querySelector('{sel}')).flexWrap")
            assert wrap == "wrap", (sel, wrap)
        bg = self.page.evaluate("getComputedStyle(document.querySelector('#boardBadge')).backgroundColor")
        assert bg != "rgb(37, 99, 235)", bg  # bukan biru accent-fill
        # Badge status di kartu menunggu juga netral, bukan biru filled.
        chip_bg = self.page.evaluate(
            "getComputedStyle(document.querySelector(\".task-card .status-chip[data-status='menunggu_persetujuan']\")).backgroundColor")
        assert chip_bg != "rgb(37, 99, 235)", chip_bg
        # Di 390 semua chip agent utuh kelihatan, tidak ada yang kepotong kanan.
        self.page.set_viewport_size({"width": 390, "height": 800})
        clipped = self.page.evaluate(
            "[...document.querySelectorAll('#assigneeChips button')]"
            ".filter(b => b.getBoundingClientRect().right > document.documentElement.clientWidth + 1).length")
        assert clipped == 0, clipped
        labels = self.page.evaluate(
            "[...document.querySelectorAll('#assigneeChips button')].map(b => b.textContent.trim())")
        assert any("Sebar" in t for t in labels), labels

    def test_history_and_audit_labels_human(self):
        self._open_waiting_detail()
        self.page.wait_for_function("document.querySelector('#taskAudit').textContent.includes('disetujui')")
        text = self.page.text_content("#taskDetail")
        assert "Dikerjakan oleh Rakit" in text
        assert "Menunggu persetujuan oleh Rakit" in text
        assert "menunggu_persetujuan" not in text
        assert "task.approved" not in text

    def test_composer_recipient_indicator(self):
        ind = self.page.text_content("#recipientIndicator")
        assert "ruang tim" in ind.lower(), ind
        self.page.fill("#input", "@rakit tolong cek")
        self.page.wait_for_function("document.querySelector('#recipientIndicator').textContent.includes('@rakit')")
        self.page.fill("#input", "@semua halo")
        self.page.wait_for_function("document.querySelector('#recipientIndicator').textContent.includes('semua agent')")
        self.page.fill("#input", "halo @gaet dan @kulik")
        self.page.wait_for_function("document.querySelector('#recipientIndicator').textContent.includes('@gaet') && document.querySelector('#recipientIndicator').textContent.includes('@kulik')")

    def test_room_chips_filter_messages(self):
        self._reload_with_messages([
            self._msg(1, "sofyan", "bahas kantor", ["rakit"], room="kantor-ai"),
            self._msg(2, "sofyan", "bahas kenfa", ["rakit"], room="kenfa"),
        ])
        self.page.wait_for_selector("#roomChips button[data-value='kantor-ai']")
        self.page.click("#roomChips button[data-value='kantor-ai']")
        self.page.wait_for_timeout(200)
        visible = " ".join(el.inner_text() for el in self.page.query_selector_all(".msg") if el.is_visible())
        assert "bahas kantor" in visible and "bahas kenfa" not in visible, visible
        assert "kantor-ai" in self.page.text_content("#roomTitle")
        self.page.click("#roomChips button[data-value='']")
        self.page.wait_for_timeout(200)
        visible = " ".join(el.inner_text() for el in self.page.query_selector_all(".msg") if el.is_visible())
        assert "bahas kantor" in visible and "bahas kenfa" in visible, visible

    def test_new_room_sends_to_that_room(self):
        self.page.fill("#newRoomInput", "SaaS Katalog WA")
        self.page.click("#newRoomBtn")
        self.page.wait_for_selector("#roomChips button[data-value='saas-katalog-wa']")
        assert "saas-katalog-wa" in self.page.text_content("#roomTitle")
        self.page.fill("#input", "@rakit mulai topik ini")
        self.page.click("#sendBtn")
        self.page.wait_for_timeout(300)
        sent = self.server.state["posted_messages"]
        assert sent and sent[-1].get("room") == "saas-katalog-wa", sent

    def _att_msg(self, id, filename, size, mime):
        m = self._msg(id, "rakit", "(lampiran)", ["sofyan"])
        m.update({"attachment_id": id + 100, "attachment_filename": filename,
                  "attachment_size": size, "attachment_mime": mime})
        return m

    def test_attachment_image_preview_and_file_card(self):
        captioned = self._att_msg(3, "dengan-caption.png", 102400, "image/png")
        captioned["body"] = "ini caption asli"
        self._reload_with_messages([
            self._att_msg(1, "foto-board.png", 204800, "image/png"),
            self._att_msg(2, "laporan-final.pdf", 1536000, "application/pdf"),
            captioned,
        ])
        # Placeholder "(lampiran)" tidak tampil di atas preview; caption asli tampil.
        bodies = [b.inner_text() for b in self.page.query_selector_all(".msg .body")]
        assert "(lampiran)" not in bodies, bodies
        assert "ini caption asli" in bodies, bodies
        self.page.wait_for_selector(".att-img")
        cap = self.page.text_content(".att-img-cap")
        assert "foto-board.png" in cap and "200 KB" in cap, cap
        card = self.page.text_content(".att-card")
        assert "laporan-final.pdf" in card and "1,5 MB" in card and "PDF" in card, card

    def test_select_file_tray_progress_and_send(self):
        self.server.state["slow_upload"] = True
        self.page.set_input_files("#fileInput", {
            "name": "catatan.txt", "mimeType": "text/plain",
            "buffer": b"isi catatan tim" * 100})
        self.page.wait_for_selector("#fileTray:not([hidden])")
        # Tray aktif: Kirim composer nonaktif, Kirim lampiran aksi utama.
        assert self.page.is_disabled("#sendBtn")
        assert "catatan.txt" in self.page.text_content("#fileTrayName")
        assert "KB" in self.page.text_content("#fileTraySize")
        self.page.click("#fileSendBtn")
        self.page.wait_for_selector("#uploadProgress:not([hidden])")
        label = self.page.text_content("#uploadLabel")
        assert "catatan.txt" in label, label
        self.page.wait_for_function(
            "() => document.querySelector('#fileTray').hidden", timeout=5000)
        sent = self.server.state["posted_messages"]
        assert sent and sent[-1].get("attachment_id") == 77, sent
        assert self.server.state["uploads"][0]["filename"] == "catatan.txt"
        assert not self.page.is_disabled("#sendBtn")

    def test_oversize_file_inline_error_no_alert(self):
        dialogs = []
        self.page.on("dialog", lambda d: dialogs.append(d.message))
        self.page.evaluate("""() => {
          const f = new File([new Uint8Array(26 * 1024 * 1024)], "raksasa.zip",
                             {type: "application/zip"});
          stageFile(f);
        }""")
        self.page.wait_for_selector("#attError:not([hidden])")
        err = self.page.text_content("#attErrorText")
        assert "25 MB" in err and "raksasa.zip" in err, err
        assert self.page.is_hidden("#fileTray")
        assert dialogs == [], dialogs
        self.page.click("#attErrorClose")
        assert self.page.is_hidden("#attError")

    def test_upload_failure_inline_error_and_retry(self):
        self.server.state["fail_upload"] = True
        self.page.set_input_files("#fileInput", {
            "name": "data.json", "mimeType": "application/json", "buffer": b"{}"})
        self.page.wait_for_selector("#fileTray:not([hidden])")
        self.page.click("#fileSendBtn")
        self.page.wait_for_selector("#attError:not([hidden])")
        assert "Upload gagal" in self.page.text_content("#attErrorText")
        assert self.page.is_visible("#attRetryBtn")
        # Hierarki aksi state error: Coba lagi satu-satunya primer,
        # Kirim lampiran nonaktif netral, Batal aktif putih berbingkai.
        assert self.page.is_disabled("#fileSendBtn")
        assert not self.page.is_disabled("#fileCancelBtn")
        styles = self.page.evaluate("""() => {
          const bg = id => getComputedStyle(document.querySelector(id)).backgroundColor;
          return {retry: bg("#attRetryBtn"), send: bg("#fileSendBtn"),
                  cancel: bg("#fileCancelBtn")};
        }""")
        assert styles["retry"] == "rgb(37, 99, 235)", styles
        assert styles["send"] != "rgb(37, 99, 235)", styles
        assert styles["cancel"] == "rgb(255, 255, 255)", styles
        self.server.state["fail_upload"] = False
        self.page.click("#attRetryBtn")
        self.page.wait_for_function(
            "() => document.querySelector('#fileTray').hidden", timeout=5000)
        assert self.server.state["posted_messages"][-1].get("attachment_id") == 77

    def test_drag_drop_stages_file_with_overlay(self):
        self.page.evaluate("""() => {
          const dt = new DataTransfer();
          dt.items.add(new File(["halo"], "seret.txt", {type: "text/plain"}));
          const view = document.querySelector("#roomView");
          view.dispatchEvent(new DragEvent("dragenter", {bubbles: true, dataTransfer: dt}));
          window._dt = dt;
        }""")
        assert self.page.evaluate(
            "() => getComputedStyle(document.querySelector('#dropOverlay')).display") == "flex"
        self.page.evaluate("""() => {
          document.querySelector("#roomView").dispatchEvent(
            new DragEvent("drop", {bubbles: true, dataTransfer: window._dt}));
        }""")
        self.page.wait_for_selector("#fileTray:not([hidden])")
        assert "seret.txt" in self.page.text_content("#fileTrayName")
        assert not self.page.evaluate(
            "() => document.body.classList.contains('dragging')")

    def test_paste_image_stages_attachment(self):
        self.page.evaluate("""() => {
          const dt = new DataTransfer();
          dt.items.add(new File([new Uint8Array([137,80,78,71])], "x.png",
                                {type: "image/png"}));
          document.querySelector("#input").dispatchEvent(
            new ClipboardEvent("paste", {bubbles: true, clipboardData: dt}));
        }""")
        self.page.wait_for_selector("#fileTray:not([hidden])")
        name = self.page.text_content("#fileTrayName")
        assert name.startswith("tempelan-") and name.endswith(".png"), name
        assert self.page.query_selector("#fileTray img") is not None

    def test_download_failure_inline_retry(self):
        self.server.state["fail_download"] = True
        self._reload_with_messages([
            self._att_msg(1, "arsip.zip", 5120, "application/zip")])
        self.page.wait_for_selector(".att-card")
        self.page.click(".att-card")
        self.page.wait_for_selector(".att-err")
        assert "Unduh gagal" in self.page.text_content(".att-err")
        self.server.state["fail_download"] = False
        with self.page.expect_download() as dl:
            self.page.click(".att-err button")
        assert dl.value.suggested_filename == "arsip.zip"

    def test_attachment_mobile_390_no_overflow(self):
        self._reload_with_messages([
            self._att_msg(1, "nama-file-yang-sangat-panjang-sekali-untuk-uji-mobile.png",
                          204800, "image/png"),
            self._att_msg(2, "dokumen-panjang-namanya-banget.pdf", 9000,
                          "application/pdf"),
        ])
        self.page.wait_for_selector(".att-img")
        self.page.set_viewport_size({"width": 390, "height": 800})
        self.page.set_input_files("#fileInput", {
            "name": "lampiran-mobile.txt", "mimeType": "text/plain",
            "buffer": b"x" * 500})
        self.page.wait_for_selector("#fileTray:not([hidden])")
        overflow = self.page.evaluate(
            "() => document.documentElement.scrollWidth - innerWidth")
        assert overflow <= 0, overflow


    def test_v5_icon_rail_and_agents_drawer_toggle(self):
        self.page.set_viewport_size({"width": 1280, "height": 800})
        self.page.wait_for_selector("aside.left.rail")
        rail_w = self.page.evaluate("() => document.querySelector('aside.left.rail').getBoundingClientRect().width")
        assert 56 <= rail_w <= 68, f"expected ~60px icon rail, got {rail_w}"
        assert not self.page.evaluate("() => document.body.classList.contains('agents-open')")
        self.page.click("#toggleAgentsBtn")
        assert self.page.evaluate("() => document.body.classList.contains('agents-open')")
        self.page.click("#railAgentsBtn")
        assert not self.page.evaluate("() => document.body.classList.contains('agents-open')")

    def test_v5_workspace_view_tabs(self):
        self.page.set_viewport_size({"width": 1280, "height": 800})
        self.page.click("#navWorkspaceBtn")
        self.page.wait_for_selector("#workspaceView:not([hidden])")
        for tab in ("prompts", "crons", "accounts", "skills"):
            self.page.click(f"[data-ws-tab='{tab}']")
            assert self.page.is_visible(f"[data-ws-pane='{tab}']")

    def test_v5_admin_modal_open_close(self):
        self.page.set_viewport_size({"width": 1280, "height": 800})
        self.page.click("#navAdminBtn")
        self.page.wait_for_selector("#adminModal:not([hidden])")
        self.page.keyboard.press("Escape")
        assert self.page.get_attribute("#adminModal", "hidden") is not None

    def test_v5_quick_palette_ctrl_k_and_lightbox_dom(self):
        self.page.set_viewport_size({"width": 1280, "height": 800})
        self.page.keyboard.press("Control+k")
        self.page.wait_for_selector("#quickPalette:not([hidden])")
        self.page.keyboard.press("Escape")
        assert self.page.get_attribute("#quickPalette", "hidden") is not None
        assert self.page.query_selector("#imgLightbox") is not None

if __name__ == "__main__":
    unittest.main()
