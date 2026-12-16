# Ruang Noir App V2 (Papan Tugas & Routing UX) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Membangun UI V2 di `app/ui/index.html`: Papan Tugas interaktif (list, filter, detail, approve/reject owner, audit) dan Routing UX Ruang tim (chips filter penerima, badge penerima, warna author, autocomplete @mention), dengan reskin total terang editorial, tanpa perubahan backend.

**Architecture:** Evolusi satu file in-place. Token `:root` diganti ke palet terang editorial terukur; area tengah menjadi dua view yang berganti lewat nav (Ruang tim, Papan tugas); board membaca API Hub V2 yang sudah ada (`GET /tasks`, approve/reject, `GET /audit`, event WS); chips penerima menyaring pesan di sisi UI dari field `recipients`. Logika panel Muse, WebSocket chat, polling pesan, pairing, dan lampiran dipertahankan perilakunya.

**Tech Stack:** HTML/CSS/JS vanilla satu file (453 baris saat plan ditulis), Tauri 2 (panel Muse via IPC yang tidak diubah), Python 3 + Playwright (Chromium headless terpasang) untuk harness test UI dan stub hub lokal, Node 24 untuk pemeriksaan sintaks JS.

**Spec:** `docs/superpowers/specs/2026-12-16-ruang-noir-app-v2-design.md`

## Global Constraints

- Branch kerja `feat/app-v2-board-routing`, bertumpuk di atas `feat/hub-v2-multi-agent`. Jangan menyentuh `main`.
- Hanya file produksi yang berubah adalah `app/ui/index.html`. File test baru hanya di `app/tests/`. Tanpa aset baru, tanpa font web, tanpa build step, tanpa dependensi proyek baru.
- Tanpa perubahan backend: tidak ada perubahan di `hub/`, `watcher/`, atau `app/src-tauri/`. Bila field yang diasumsikan tidak ada di payload, baris UI yang bergantung padanya dihilangkan (sesuai spec Bagian 1).
- Identitas selalu dari token. UI hanya memakai token pairing owner yang tersimpan (`rn_token`). Field `author` pada body `POST /messages` dihapus di Task 6.
- Warna dan kontras: nilai token di Task 1 adalah angka yang sudah diukur lolos AA dengan rumus WCAG 2.x pada saat plan ditulis (`#171512` di `#ffffff` 18,22:1; `#5d5952` di `#ffffff` 6,96:1; `#ffffff` di `#2563eb` 5,17:1; `#1d4ed8`, `#b91c1c`, `#7e22ce`, `#15803d`, `#c2410c` di `#ffffff` masing-masing ≥ 5,0:1; `#6f6a60` di `#ffffff` 5,38:1). Gate kontras Task 1 mengukur ulang dari file dan harus hijau sebelum task berikutnya.
- Tanpa em dash dan en dash di teks UI dan copy baru (aturan antislop R-02 sesi ini, mode DURING). Pemisah memakai koma, titik dua, atau titik.
- Semua kontrol target sentuh ≥44px tinggi, dapat dioperasikan keyboard, focus-visible selalu terlihat, motion ≤200ms dan mati di `prefers-reduced-motion`.
- Label status dan error selalu teks, tidak pernah warna saja.
- Tidak ada kontrol mati: elemen tanpa perilaku tidak dimasukkan. Nav hanya berisi tujuan yang benar-benar ada.
- Verifikasi dijalankan sungguhan: test Playwright terhadap stub hub lokal, gate kontras dari file, dan click-through yang dicatat di Task 8. Klaim tanpa bukti eksekusi dilarang.

---

## File Structure

- Modify: `app/ui/index.html`: satu-satunya file produksi: token CSS terang editorial, struktur view Papan Tugas, logika board, chips penerima, badge penerima, autocomplete @mention, perbaikan heading.
- Create: `app/tests/contrast_gate.py`: mengurai `:root` dari `index.html` dan menegaskan rasio kontras minimum (Task 1).
- Create: `app/tests/ui_app_v2_test.py`: harness Playwright + stub hub in-process (HTTP server lokal menyajikan `app/ui/index.html` dan endpoint JSON stateful: `/messages`, `/tasks`, approve/reject, `/audit`). Dibuat di Task 2, ditambah metode test oleh task berikutnya.
- Create: `app/tests/app-v2-verification.md`: laporan bukti Task 8 (angka kontras, lebar viewport, click-through, Delivery Gate antislop).

Antarmuka antar-task (nama dipakai persis di semua task):

- Token CSS Task 1: `--bg, --panel, --panel2, --hover, --line, --line-strong, --text, --muted, --muted-strong, --accent, --accent-fill, --danger, --serif`, token agent lama `--rakit, --gaet, --kulik, --sebar, --noir, --rancang` (nilai diganti).
- DOM Task 2 (id): `#roomView`, `#boardView`, `#navRoomBtn`, `#navBoardBtn`, `#boardBadge`, `#boardCount`, `#refreshTasksBtn`, `#statusChips`, `#assigneeChips`, `#boardLoading`, `#boardError`, `#boardErrorText`, `#retryTasksBtn`, `#boardEmpty`, `#boardSplit`, `#taskList`, `#taskDetailWrap`, `#backToListBtn`, `#taskDetail`, `#boardStaleError`.
- Fungsi Task 2: `showView(name)`, `setTab(tab)`, variabel `currentView`.
- State dan fungsi Task 3: `boardState = {status:"", assignee:"", tasks:[], selectedCode:null, loaded:false}`, `STATUS_LABELS`, `fmtTime(ts)`, `agentDisplayName(id)`, `loadTasks(initial)`, `renderTaskList()`, `updateBoardBadge()`, `renderBoardChips()`.
- Fungsi Task 4: `selectTask(code)`, `renderTaskDetail(task)`, `loadTaskAudit(code)`, `backToList()`.
- Fungsi Task 5: `renderTaskActions(task)`, `approveCurrentTask()`, `submitReject()`, `toggleRejectForm(show)`, interval `boardPollTimer`.
- Fungsi dan state Task 6: `recipientFilter` (string, default `"all"`), `applyRecipientFilter()`, elemen `#recipientChips`, `#filterEmpty`; setiap `.msg` membawa `dataset.recipients`.
- Fungsi Task 7: `mentionState = {open:false, items:[], active:0, start:0}`, `updateMentionMenu()`, `closeMentionMenu()`, `selectMention(item)`.
- Pola lama yang dipertahankan persis: `api(path, opts)`, `esc(s)`, `$`, `AGENTS`, `addMessage(m)`, `handleEvent(ev)`, polling pesan 10 detik, toolbar panel Muse.

---

### Task 1: Reskin Token Terang Editorial dan Fondasi CSS

**Files:**
- Modify: `app/ui/index.html` (blok `:root` dan aturan CSS dasar)
- Test: `app/tests/contrast_gate.py` (baru)

**Interfaces:**
- Produces: token `--bg:#faf9f7; --panel:#ffffff; --panel2:#f3f1ec; --hover:#eae7df; --line:#ddd8cf; --line-strong:#6f6a60; --text:#171512; --muted:#5d5952; --muted-strong:#45413b; --accent:#2563eb; --accent-fill:#2563eb; --danger:#b91c1c; --serif:Georgia,"Times New Roman",Times,serif` dan nilai baru token agent `--rakit:#1d4ed8; --gaet:#b91c1c; --kulik:#7e22ce; --sebar:#15803d; --noir:#171512; --rancang:#c2410c`. Task berikutnya hanya memakai token ini, tidak menulis hex baru di luar daftar ini kecuali Task 5 memakai `--danger` yang sama.

- [ ] **Step 1: Tulis gate kontras yang gagal pada token lama**

Create `app/tests/contrast_gate.py`:

```python
import pathlib, re, sys

HTML = pathlib.Path("app/ui/index.html").read_text()

def lum(hexc):
    hexc = hexc.lstrip("#")
    rgb = [int(hexc[i:i+2], 16) / 255 for i in (0, 2, 4)]
    lin = [c / 12.92 if c <= 0.03928 else ((c + 0.055) / 1.055) ** 2.4 for c in rgb]
    return 0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2]

def cr(a, b):
    l1, l2 = sorted([lum(a), lum(b)], reverse=True)
    return (l1 + 0.05) / (l2 + 0.05)

m = re.search(r":root\{(.*?)\}", HTML, re.S)
assert m, "blok :root tidak ditemukan"
TOK = {k.strip(): v.strip().rstrip(";") for k, v in
       re.findall(r"(--[\w-]+)\s*:\s*([^;]+);", m.group(1))}

# (teks, latar, minimum): teks normal AA 4.5, batas interaktif non-teks 3.0
PAIRS = [
    ("--text", "--panel", 4.5), ("--text", "--bg", 4.5), ("--text", "--panel2", 4.5),
    ("--muted", "--panel", 4.5), ("--muted", "--bg", 4.5), ("--muted", "--panel2", 4.5),
    ("--muted-strong", "--panel", 4.5),
    ("--accent", "--panel", 4.5), ("--accent", "--bg", 4.5),
    ("--danger", "--panel", 4.5),
    ("--line-strong", "--panel", 3.0),
]
for name in ["--rakit", "--gaet", "--kulik", "--sebar", "--rancang"]:
    PAIRS.append((name, "--panel", 4.5))
    PAIRS.append((name, "--bg", 4.5))

fails = []
for fg, bg, need in PAIRS:
    if TOK.get(fg) is None or TOK.get(bg) is None:
        fails.append(f"token hilang: {fg} / {bg}"); continue
    r = cr(TOK[fg], TOK[bg])
    print(f"{fg} {TOK[fg]} di {bg} {TOK[bg]}: {r:.2f} (min {need})")
    if r < need: fails.append(f"kontras {fg} di {bg} = {r:.2f} < {need}")
r = cr("#ffffff", TOK["--accent-fill"]); print(f"#ffffff di --accent-fill: {r:.2f} (min 4.5)")
if r < 4.5: fails.append(f"teks putih di accent-fill = {r:.2f} < 4.5")
for old in ["#0a0a0b", "#121214", "#17171a", "#26262b", "#1e1e22"]:
    if old in HTML: fails.append(f"hex gelap lama masih ada: {old}")
print(f"total pasangan diukur: {len(PAIRS) + 1}")
if fails:
    print("FAIL:"); [print(" -", f) for f in fails]; sys.exit(1)
print("KONTRAST GATE PASS")
```

- [ ] **Step 2: Jalankan, pastikan gagal pada token lama**

Run: `python3 app/tests/contrast_gate.py`
Expected: exit 1, daftar FAIL memuat token lama (mis. `--muted` lama `#9a9aa3` di bawah 4.5 di latar terang dan hex gelap lama ditemukan).

- [ ] **Step 3: Ganti blok `:root` dan aturan dasar**

Replace the entire `:root{ ... }` block (currently lines 8-18) with:

```css
  :root{
    --bg:#faf9f7; --panel:#ffffff; --panel2:#f3f1ec; --hover:#eae7df;
    --line:#ddd8cf; --line-strong:#6f6a60;
    --text:#171512; --muted:#5d5952; --muted-strong:#45413b;
    --accent:#2563eb; --accent-fill:#2563eb; --danger:#b91c1c;
    /* Nilai token agent digelapkan khusus untuk teks di latar terang.
       Angka di atas sudah diukur lolos AA; gate kontras mengunci ulang. */
    --rakit:#1d4ed8; --gaet:#b91c1c; --kulik:#7e22ce; --sebar:#15803d; --noir:#171512;
    --rancang:#c2410c;
    --serif:Georgia,"Times New Roman",Times,serif;
    /* Lebar panel Muse, harus sama dengan panel_geometry di Rust. */
    --panel-w:min(540px,45vw);
  }
```

Then make exactly these rule changes in the existing stylesheet:

1. `body{...}` add `color-scheme:light;` and change `background:var(--bg)` stays (token changed so automatic).
2. After `button{font:inherit;cursor:pointer}` add `button:disabled{cursor:not-allowed}`.
3. `h1{font-size:17px;...}` menjadi `{font-family:var(--serif);font-size:20px;margin:0 0 4px;letter-spacing:.02em}`.
4. `.agent:hover{background:#1e1e22}` menjadi `background:var(--hover)`.
5. Border kontrol interaktif memakai `--line-strong`: `textarea{border:1px solid var(--line-strong);...}`, `.pairing input{border:1px solid var(--line-strong);...}`, `.attach{border:1px solid var(--line-strong);...}`, `.decision button{border:1px solid var(--line-strong);...}`, `#panelBar button{border:1px solid var(--line-strong);...}`.
6. `.err{color:var(--gaet);...}` menjadi `color:var(--danger);...`.
7. Motion: tepat sebelum `@media (max-width:1279px)` tambahkan:

```css
  button,.agent,.nav-item{transition:background-color 160ms ease-out,border-color 160ms ease-out,transform 160ms ease-out}
  button:active{transform:scale(.97)}
  @media (prefers-reduced-motion: reduce){
    button,.agent,.nav-item,.task-card,.task-chip{transition:none}
    button:active{transform:none}
  }
```

(`.task-card` dan `.task-chip` belum ada di task ini; aturan yang menyebut kelas yang belum ada tidak berpengaruh dan menjadi aktif saat kelas itu dibuat task berikutnya.)

- [ ] **Step 4: Jalankan gate dan pemeriksaan sintaks**

Run: `python3 app/tests/contrast_gate.py` Expected: `KONTRAST GATE PASS`, semua pasangan PASS (angka terukur sama dengan Global Constraints, dibulatkan dua desimal oleh script).
Run: `python3 -c 'import re,pathlib; s=pathlib.Path("app/ui/index.html").read_text(); pathlib.Path("/tmp/app-v2.js").write_text(re.search(r"<script>(.*)</script>", s, re.S).group(1))' && node --check /tmp/app-v2.js` Expected: exit 0 tanpa output.

- [ ] **Step 5: Commit**

```bash
git add app/ui/index.html app/tests/contrast_gate.py
git commit -m "feat(app-v2): reskin token terang editorial dan fondasi CSS"
```

---

### Task 2: Struktur View, Navigasi, dan Harness Test Awal

**Files:**
- Modify: `app/ui/index.html` (HTML nav/main, CSS layout board, JS `showView`/`setTab`)
- Test: `app/tests/ui_app_v2_test.py` (baru: stub hub stateful + Playwright)

**Interfaces:**
- Consumes: token Task 1; fungsi lama `api`, `esc`, `$`, `AGENTS`, `handleEvent`, tab handler lama (diganti di task ini).
- Produces: DOM ids persis seperti daftar File Structure di atas; `showView(name)`, `setTab(tab)`, `currentView`; `.task-card` belum dibuat (Task 3). Stub hub dengan `server.state` berisi `messages`, `tasks`, `audit`, `posted_messages`, `approvals`, `rejects`, `fail_tasks` (bool), `approve_conflict` (bool). Endpoint stub: `GET /` menyajikan file index.html, `GET /messages?since_id=`, `POST /messages`, `GET /tasks?status=&assignee=`, `POST /tasks/{code}/approve`, `POST /tasks/{code}/reject`, `GET /audit`. WebSocket tidak diimplementasikan stub (halaman menoleransi kegagalan WS lewat jalur pollingnya; test menyaring error konsol WebSocket).

- [ ] **Step 1: Tulis harness dan test navigasi yang gagal**

Create `app/tests/ui_app_v2_test.py` with this exact content:

```python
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
        else: self._json({"error": "tidak ditemukan"}, 404)
    def do_POST(self):
        u = urlparse(self.path); st = self.server.state; body = self._body()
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

if __name__ == "__main__":
    unittest.main()
```

- [ ] **Step 2: Jalankan, pastikan gagal**

Run: `python3 -m unittest app.tests.ui_app_v2_test -v` (bila namespace package menghalangi, jalankan `python3 -m unittest discover -s app/tests -v`)
Expected: FAIL, `#navBoardBtn` tidak ditemukan (nav lama hanya tombol disabled).

- [ ] **Step 3: Struktur HTML view, nav, CSS layout board, dan fungsi view**

1. Replace the left aside nav buttons (currently the `Ruang tim`, `Tooling, menyusul`, `Conversation, menyusul` buttons) with:

```html
    <button class="nav-item active" id="navRoomBtn" type="button">Ruang tim</button>
    <button class="nav-item" id="navBoardBtn" type="button">Papan tugas <span class="badge" id="boardBadge">0</span></button>
```

Add CSS: `.nav-item{position:relative} #boardBadge{float:right;margin-left:0}`. The existing `.badge` rule (`display:none`, `.on{display:block}`) is reused; text is set by Task 3.

2. Wrap the existing room contents: inside `<main>`, wrap `<div class="room-head">`, `<div id="messages">`, and `<div class="composer">` in `<div id="roomView">...</div>` and append the board section as a sibling (exact markup):

```html
    <section id="boardView" hidden aria-label="Papan tugas">
      <div class="board-head">
        <h2 class="board-title">Papan tugas</h2>
        <span id="boardCount" class="board-count"></span>
        <span class="board-head-spacer"></span>
        <button id="refreshTasksBtn" type="button">Refresh</button>
      </div>
      <div class="chips" id="statusChips" role="group" aria-label="Filter status tugas"></div>
      <div class="chips" id="assigneeChips" role="group" aria-label="Filter agent"></div>
      <p id="boardLoading" class="board-state" hidden>Memuat tugas…</p>
      <div id="boardError" class="board-state" hidden>
        <p id="boardErrorText">Hub tidak terjangkau.</p>
        <button id="retryTasksBtn" type="button">Coba lagi</button>
      </div>
      <p id="boardEmpty" class="board-state" hidden></p>
      <div id="boardSplit" class="board-split">
        <div id="taskList" class="task-list" role="list" aria-label="Daftar tugas"></div>
        <div id="taskDetailWrap" class="task-detail-wrap" hidden>
          <button id="backToListBtn" type="button" class="back-btn">Kembali ke daftar</button>
          <div id="taskDetail"></div>
        </div>
      </div>
      <p id="boardStaleError" class="board-stale" hidden></p>
    </section>
```

3. Heading fixes in the same edit: `.room-head b` becomes `<h2 class="room-title">Ruang tim</h2>` (keep the `conn` span); right aside `h1` becomes `h2`; pairing screen `h1` becomes `h2`.

4. Add CSS (place after `.composer` rules):

```css
  #roomView{display:flex;flex-direction:column;min-height:0;flex:1}
  #boardView{flex:1;min-height:0;overflow:auto;padding:18px}
  .board-head{display:flex;align-items:center;gap:10px;margin-bottom:12px}
  .board-title{font-family:var(--serif);font-size:20px;margin:0}
  .board-head-spacer{flex:1}
  .board-count{color:var(--muted);font-size:13px}
  #refreshTasksBtn,#retryTasksBtn{background:var(--panel2);color:var(--text);border:1px solid var(--line-strong);border-radius:8px;padding:0 16px;min-height:44px}
  .chips{display:flex;gap:6px;overflow-x:auto;padding:2px 2px 10px;scrollbar-width:none}
  .chips::-webkit-scrollbar{display:none}
  .chips button{flex:none;background:var(--panel);color:var(--muted-strong);border:1px solid var(--line-strong);border-radius:999px;padding:0 14px;min-height:44px;font-size:13px}
  .chips button[aria-pressed="true"]{background:var(--accent-fill);border-color:var(--accent-fill);color:#fff}
  .board-state{color:var(--muted-strong);text-align:center;margin:auto;max-width:380px;line-height:1.6;padding:24px 8px}
  .board-stale{color:var(--gaet);font-size:13px;margin:10px 0 0}
  .board-split{display:grid;grid-template-columns:320px minmax(0,1fr);gap:16px;align-items:start}
  .task-list{display:flex;flex-direction:column;gap:8px;min-width:0}
  .task-detail-wrap{min-width:0;background:var(--panel);border:1px solid var(--line);border-radius:12px;padding:16px}
  .back-btn{display:none;background:var(--panel2);color:var(--text);border:1px solid var(--line-strong);border-radius:8px;padding:0 14px;min-height:44px;margin-bottom:12px}
  @media (max-width:1099px){
    .board-split{grid-template-columns:minmax(0,1fr)}
    body.board-detail-open #taskList{display:none}
    body.board-detail-open .back-btn{display:block}
  }
```

5. Mobile rules: delete the two lines `body[data-tab="tooling"] aside.left{display:block}` and `body[data-tab="tooling"] main{display:none}` (tooling tab now shows main). Change the mobile tab label `<button data-tab-btn="tooling" type="button">Tooling</button>` to `Tugas`. Add `aria-label="Navigasi utama"` to the desktop left `aside` element (`aria-label` on complementary landmarks) and `aria-label="Navigasi mobile"` to `nav.tabs`.

6. Replace the existing tab-button wiring block with view-aware logic and add nav handlers (place after `renderPanelSwitch` definitions, before `document.querySelectorAll("[data-tab-btn]")...` old block which is deleted):

```javascript
let currentView = "room";
function setTab(tab){
  document.body.dataset.tab = tab;
  document.querySelectorAll("[data-tab-btn]").forEach(b =>
    b.classList.toggle("active", b.dataset.tabBtn === tab));
}
function showView(name){
  currentView = name;
  $("roomView").hidden = name !== "room";
  $("boardView").hidden = name !== "board";
  $("navRoomBtn").classList.toggle("active", name === "room");
  $("navBoardBtn").classList.toggle("active", name === "board");
  if (name === "board") setTab("tooling");
  else if (document.body.dataset.tab === "tooling") setTab("ruang");
}
$("navRoomBtn").onclick = () => showView("room");
$("navBoardBtn").onclick = () => showView("board");
document.querySelectorAll("[data-tab-btn]").forEach(btn => {
  btn.onclick = () => {
    const t = btn.dataset.tabBtn;
    if (t === "tooling") showView("board");
    else if (t === "ruang") { showView("room"); setTab("ruang"); }
    else setTab(t);
  };
});
```

Note: `$("roomView")`/elements exist before this script runs (script is at end of body), same pattern as existing `$("agent")` wiring.

- [ ] **Step 4: Jalankan test harness**

Run: `python3 -m unittest discover -s app/tests -p 'ui_*.py' -v`
Expected: 2 tests PASS (`test_nav_switches_views_desktop`, `test_mobile_tab_tugas_shows_board`).

- [ ] **Step 5: Jalankan gate kontras dan sintaks, lalu commit**

Run: `python3 app/tests/contrast_gate.py` Expected: PASS (unchanged).
Run: `python3 -c 'import re,pathlib; s=pathlib.Path("app/ui/index.html").read_text(); pathlib.Path("/tmp/app-v2.js").write_text(re.search(r"<script>(.*)</script>", s, re.S).group(1))' && node --check /tmp/app-v2.js` Expected: exit 0.

```bash
git add app/ui/index.html app/tests/ui_app_v2_test.py
git commit -m "feat(app-v2): struktur view papan tugas dan navigasi"
```

---

### Task 3: Data Layer Board, Daftar, Filter, dan Badge

**Files:**
- Modify: `app/ui/index.html` (JS board: state, chips, load, render list)
- Test: `app/tests/ui_app_v2_test.py` (tambah 5 metode test)

**Interfaces:**
- Consumes: DOM Task 2; `api(path, opts)` lama; `esc`, `$`, `AGENTS`; endpoint `GET /tasks`.
- Produces: `boardState`, `STATUS_LABELS`, `fmtTime(ts)`, `agentDisplayName(id)`, `renderBoardChips()`, `loadTasks(initial)`, `renderTaskList()`, `updateBoardBadge()`. `loadTasks` dipanggil Task 4/5 setelah aksi dan saat event WS. Tombol `#refreshTasksBtn` dan `#retryTasksBtn` terhubung di task ini.

- [ ] **Step 1: Tambahkan test yang gagal untuk list, filter, badge, empty, error**

Append these methods inside `UiAppV2Tests` (before the `if __name__` block):

```python
    def _open_board(self):
        self.page.click("#navBoardBtn")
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
```

- [ ] **Step 2: Jalankan, pastikan gagal**

Run: `python3 -m unittest discover -s app/tests -p 'ui_*.py' -v`
Expected: 5 metode baru FAIL (`.task-card` tidak pernah muncul; daftar masih kosong).

- [ ] **Step 3: Implementasikan state, chips, load, dan render list**

Add this CSS before `#panelBar` rules (after `.board-split` rules from Task 2):

```css
  .task-card{display:block;width:100%;text-align:left;background:var(--panel);color:var(--text);
    border:1px solid var(--line);border-radius:10px;padding:12px 14px;min-height:44px}
  .task-card:hover{border-color:var(--line-strong)}
  .task-card.waiting{border-color:var(--accent)}
  .task-card .code{font-variant-numeric:tabular-nums;font-weight:600;font-size:13px}
  .task-card .title{display:block;margin:4px 0 8px;overflow-wrap:anywhere}
  .task-card .row{display:flex;align-items:center;gap:8px;flex-wrap:wrap}
  .status-chip{border:1px solid var(--line-strong);border-radius:999px;padding:2px 10px;font-size:12px;color:var(--muted-strong)}
  .status-chip[data-status="menunggu_persetujuan"]{background:var(--accent-fill);border-color:var(--accent-fill);color:#fff}
  .task-card .assignee{font-size:13px;font-weight:600}
  .task-card .updated{color:var(--muted);font-size:12px;margin-left:auto}
```

Add this JS after the `showView`/`setTab` block from Task 2:

```javascript
const STATUS_LABELS = {baru:"Baru", diambil:"Diambil", dikerjakan:"Dikerjakan",
  menunggu_persetujuan:"Menunggu persetujuan", selesai:"Selesai", terblokir:"Terblokir", ditolak:"Ditolak"};
const boardState = {status:"", assignee:"", tasks:[], selectedCode:null, lastCode:null, loaded:false};
function agentDisplayName(id){
  if (id === "sofyan") return "Sofyan";
  const a = AGENTS.find(x => x[0] === id);
  return a ? a[1] : id;
}
function fmtTime(ts){
  return new Date(ts * 1000).toLocaleString("id-ID",
    {day:"numeric", month:"short", hour:"2-digit", minute:"2-digit"});
}
function renderBoardChips(){
  const mk = (container, items, current, key) => {
    container.innerHTML = items.map(([v, label]) =>
      `<button type="button" data-value="${v}" aria-pressed="${current === v}">${esc(label)}</button>`).join("");
    container.querySelectorAll("button").forEach(btn => {
      btn.onclick = () => {
        boardState[key] = btn.dataset.value;
        boardState.selectedCode = null;
        $("taskDetailWrap").hidden = true;
        document.body.classList.remove("board-detail-open");
        renderBoardChips();
        loadTasks(true);
      };
    });
  };
  mk($("statusChips"),
     [["","Semua"],["baru","Baru"],["diambil","Diambil"],["dikerjakan","Dikerjakan"],
      ["menunggu_persetujuan","Menunggu persetujuan"],["selesai","Selesai"],
      ["terblokir","Terblokir"],["ditolak","Ditolak"]],
     boardState.status, "status");
  mk($("assigneeChips"),
     [["","Semua agent"], ...AGENTS.map(([id, name]) => [id, name])],
     boardState.assignee, "assignee");
}
function renderTaskList(){
  const list = $("taskList");
  if (!boardState.tasks.length) {
    list.innerHTML = "";
    $("boardEmpty").textContent = (boardState.status || boardState.assignee)
      ? `Tidak ada tugas dengan filter ini. Ubah filter status atau agent, atau buat tugas lewat Ruang tim.`
      : `Belum ada tugas. Buat tugas pertama lewat Ruang tim dengan menyebut agent, misalnya @rakit.`;
    $("boardEmpty").hidden = false;
    $("boardCount").textContent = "";
    return;
  }
  $("boardEmpty").hidden = true;
  $("boardCount").textContent = `${boardState.tasks.length} tugas`;
  list.innerHTML = boardState.tasks.map(t => `
    <div role="listitem">
    <button type="button" class="task-card${t.status === "menunggu_persetujuan" ? " waiting" : ""}"
      data-code="${esc(t.code)}" aria-label="${esc(t.code)} ${esc(t.title)}">
      <span class="code">${esc(t.code)}</span>
      <span class="title">${esc(t.title)}</span>
      <span class="row">
        <span class="status-chip" data-status="${esc(t.status)}">${esc(STATUS_LABELS[t.status] || t.status)}</span>
        <span class="assignee" style="color:var(--${esc(t.assignee)})">${esc(agentDisplayName(t.assignee))}</span>
        <span class="updated">${esc(fmtTime(t.updated_at))}</span>
      </span>
    </button>
    </div>`).join("");
  list.querySelectorAll(".task-card").forEach(card => {
    card.onclick = () => selectTask(card.dataset.code);
  });
}
async function updateBoardBadge(){
  try {
    const data = await api("/tasks?status=menunggu_persetujuan");
    const n = (data.tasks || []).length;
    const badge = $("boardBadge");
    badge.textContent = n;
    badge.classList.toggle("on", n > 0);
  } catch (e) { /* badge tetap apa adanya */ }
}
async function loadTasks(initial = false){
  const firstLoad = initial || !boardState.loaded;
  if (firstLoad) { $("boardLoading").hidden = false; $("boardError").hidden = true; }
  const q = new URLSearchParams();
  if (boardState.status) q.set("status", boardState.status);
  if (boardState.assignee) q.set("assignee", boardState.assignee);
  try {
    const data = await api("/tasks?" + q.toString());
    boardState.tasks = data.tasks || [];
    boardState.loaded = true;
    $("boardLoading").hidden = true;
    $("boardError").hidden = true;
    $("boardStaleError").hidden = true;
    renderTaskList();
    updateBoardBadge();
  } catch (e) {
    $("boardLoading").hidden = true;
    if (!boardState.loaded) {
      $("boardErrorText").textContent = "Hub tidak terjangkau. Periksa koneksi lalu coba lagi.";
      $("boardError").hidden = false;
    } else {
      $("boardStaleError").textContent = "Gagal memuat ulang tugas. Menampilkan data terakhir.";
      $("boardStaleError").hidden = false;
    }
  }
}
renderBoardChips();
$("refreshTasksBtn").onclick = () => loadTasks(false);
$("retryTasksBtn").onclick = () => loadTasks(true);
```

Hook loading into view switch: in `showView`, add at the end `if (name === "board" && !boardState.loaded) loadTasks(true);`. Note: `showView` is defined before `boardState` in source order, but `showView` only runs on click after full script evaluation, so referencing `boardState` inside the function body is safe. Edit the `showView` body in this task to append that line.

`selectTask` is referenced by `renderTaskList` but defined in Task 4. To keep this task green standalone, Task 3 also adds a temporary definition that Task 4 replaces:

```javascript
function selectTask(code){
  boardState.selectedCode = code;
}
```

Task 4 replaces this exact function (plan says so in its Step 3).

- [ ] **Step 4: Jalankan semua test UI**

Run: `python3 -m unittest discover -s app/tests -p 'ui_*.py' -v`
Expected: 7 tests PASS (2 dari Task 2 + 5 baru).

- [ ] **Step 5: Commit**

```bash
git add app/ui/index.html app/tests/ui_app_v2_test.py
git commit -m "feat(app-v2): daftar dan filter papan tugas dari API"
```

---

### Task 4: Detail Tugas, Riwayat, dan Audit Terkait

**Files:**
- Modify: `app/ui/index.html` (CSS detail, `selectTask`/`renderTaskDetail`/`loadTaskAudit`/`backToList`)
- Test: `app/tests/ui_app_v2_test.py` (tambah 3 metode)

**Interfaces:**
- Consumes: `boardState.tasks`, `renderTaskList`, `fmtTime`, `agentDisplayName`, `STATUS_LABELS`, `esc`, `api`; DOM `#taskDetailWrap`, `#taskDetail`, `#backToListBtn` dari Task 2.
- Produces: definisi penuh `selectTask(code)`, `renderTaskDetail(task)`, `loadTaskAudit(code)`, `backToList()`. Elemen dinamis di dalam detail: `#taskActions` (kosong di task ini; Task 5 mengisinya), `#taskAudit`. Task 5 memanggil `renderTaskDetail` ulang setelah aksi.

- [ ] **Step 1: Tambahkan test detail yang gagal**

Append methods:

```python
    def test_detail_shows_meta_history_and_audit(self):
        self._open_board()
        self.page.wait_for_selector(".task-card")
        self.page.click("#statusChips button[data-value='menunggu_persetujuan']")
        self.page.wait_for_selector(".task-card")
        self.page.click(".task-card")
        self.page.wait_for_selector("#taskDetail .task-title")
        text = self.page.text_content("#taskDetail")
        assert "Selesaikan API" in text and "RK-002" in text
        assert "rakit" in text.lower() or "Rakit" in text
        assert "Keputusan terkait #7" in text
        assert "menunggu_persetujuan" in text or "Menunggu persetujuan" in text
        assert "task.approved" in text
        assert "task.scope_rejected" not in text
        assert "https://example.com/hasil" in text
        assert "dikerjakan" in text  # entri riwayat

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
```

- [ ] **Step 2: Jalankan, pastikan gagal**

Run: `python3 -m unittest discover -s app/tests -p 'ui_*.py' -v`
Expected: 3 metode baru FAIL (`#taskDetail .task-title` tidak muncul).

- [ ] **Step 3: Implementasikan detail**

Add CSS before `#panelBar` rules:

```css
  .task-title{font-family:var(--serif);font-size:20px;margin:0 0 6px;overflow-wrap:anywhere}
  .task-meta{display:grid;grid-template-columns:repeat(auto-fit,minmax(150px,1fr));gap:10px 18px;margin:14px 0}
  .task-meta dt{font-size:12px;color:var(--muted);margin:0}
  .task-meta dd{margin:2px 0 0;overflow-wrap:anywhere}
  .task-detail-text{white-space:pre-wrap;word-break:break-word;line-height:1.55}
  .task-section-title{font-size:14px;margin:20px 0 8px}
  .history-list,.audit-list{margin:0;padding-left:18px;line-height:1.6}
  .task-detail-wrap a{color:var(--accent)}
  .mono{font-variant-numeric:tabular-nums}
```

Replace the temporary `selectTask` from Task 3 with:

```javascript
function selectTask(code){
  const task = boardState.tasks.find(t => t.code === code);
  if (!task) return;
  boardState.selectedCode = code;
  boardState.lastCode = code;
  renderTaskDetail(task);
  $("taskDetailWrap").hidden = false;
  document.body.classList.add("board-detail-open");
  if (window.innerWidth < 1100) $("backToListBtn").focus();
}
function backToList(){
  $("taskDetailWrap").hidden = true;
  document.body.classList.remove("board-detail-open");
  boardState.selectedCode = null;
  const card = document.querySelector(`.task-card[data-code="${CSS.escape(boardState.lastCode || "")}"]`);
  if (card) card.focus();
}
$("backToListBtn").onclick = backToList;
```

(`boardState.lastCode` retains the code after `selectedCode` is cleared so focus can return to its card.)

Add `renderTaskDetail` and `loadTaskAudit`:

```javascript
function renderTaskDetail(task){
  const roleOf = id => (AGENTS.find(a => a[0] === id) || [])[2] || "";
  const meta = [
    ["Kode", `<span class="mono">${esc(task.code)}</span>`],
    ["Status", esc(STATUS_LABELS[task.status] || task.status)],
    ["Assignee", `<span style="color:var(--${esc(task.assignee)})">${esc(agentDisplayName(task.assignee))}</span>${roleOf(task.assignee) ? " · " + esc(roleOf(task.assignee)) : ""}`],
    ["Dibuat oleh", esc(agentDisplayName(task.created_by))],
    ["Wilayah", esc(task.scope)],
    ["Deadline", task.deadline ? esc(task.deadline) : "tanpa deadline"],
    ["Dibuat", esc(fmtTime(task.created_at))],
    ["Diubah terakhir", esc(fmtTime(task.updated_at))],
  ];
  if (task.approval_decision_id != null) meta.push(["Keputusan terkait", `#${task.approval_decision_id}`]);
  const history = Array.isArray(task.history) ? task.history : [];
  $("taskDetail").innerHTML = `
    <h3 class="task-title">${esc(task.title)}</h3>
    <dl class="task-meta">${meta.map(([k, v]) => `<div><dt>${esc(k)}</dt><dd>${v}</dd></div>`).join("")}</dl>
    <p class="task-detail-text">${esc(task.detail || "")}</p>
    ${task.result_url ? `<p>Hasil: <a href="${esc(task.result_url)}" target="_blank" rel="noopener">${esc(task.result_url)}</a></p>` : ""}
    ${task.reason ? `<p>Alasan: ${esc(task.reason)}</p>` : ""}
    <div id="taskActions"></div>
    <h4 class="task-section-title">Riwayat transisi</h4>
    ${history.length
      ? `<ul class="history-list">${history.map(h =>
          `<li>${esc(h.to || "")} oleh ${esc(agentDisplayName(h.by || ""))} · ${esc(h.at ? fmtTime(h.at) : "")}${h.note ? " · " + esc(h.note) : ""}</li>`).join("")}</ul>`
      : `<p>Belum ada riwayat transisi.</p>`}
    <h4 class="task-section-title">Audit terakhir terkait</h4>
    <div id="taskAudit"><p>Memuat audit…</p></div>`;
  loadTaskAudit(task.code);
}
async function loadTaskAudit(code){
  const box = $("taskAudit");
  if (!box) return;
  try {
    const data = await api("/audit?limit=50");
    const rows = (data.audit || []).filter(a => a.target_type === "task" && String(a.target_id) === code);
    box.innerHTML = rows.length
      ? `<ul class="audit-list">${rows.map(a =>
          `<li>${esc(a.action)} · ${esc(a.actor_id)} · ${esc(fmtTime(a.created_at))}</li>`).join("")}</ul>`
      : `<p>Belum ada audit tercatat untuk tugas ini dalam 50 audit terakhir.</p>`;
  } catch (e) {
    box.innerHTML = `<p>Audit tidak terjangkau saat ini. Riwayat transisi di atas tetap lengkap.</p>`;
  }
}
```

The empty `#taskActions` div is deliberately rendered now; Task 5 fills it. An empty div is not a dead control. (The `.mono` rule is included in the CSS block above.)

- [ ] **Step 4: Jalankan test**

Run: `python3 -m unittest discover -s app/tests -p 'ui_*.py' -v`
Expected: 10 tests PASS (7 lama + 3 baru).

- [ ] **Step 5: Commit**

```bash
git add app/ui/index.html app/tests/ui_app_v2_test.py
git commit -m "feat(app-v2): detail tugas dengan riwayat dan audit"
```

---

### Task 5: Aksi Approve/Reject Owner dan Kesegaran Board

**Files:**
- Modify: `app/ui/index.html` (CSS aksi, `renderTaskActions`, handler approve/reject, wiring WS + polling board)
- Test: `app/tests/ui_app_v2_test.py` (tambah 5 metode)

**Interfaces:**
- Consumes: `renderTaskDetail` dan `#taskActions` (Task 4), `loadTasks`, `updateBoardBadge`, `handleEvent` lama, endpoint `POST /tasks/{code}/approve|reject`.
- Produces: `renderTaskActions(task)`, `approveCurrentTask()`, `submitReject()`, `toggleRejectForm(show)`, `boardPollTimer`. `renderTaskDetail` diubah satu baris untuk memanggil `renderTaskActions(task)` setelah mengisi innerHTML. Kedua handler aksi memakai objek tugas dari respons POST (approve dan reject sama-sama mengembalikan TaskRecord) untuk me-render ulang detail, karena setelah aksi tugas keluar dari daftar terfilter `menunggu_persetujuan` sehingga tidak bisa ditemukan di `boardState.tasks`.

- [ ] **Step 1: Tambahkan test aksi dan kesegaran yang gagal**

Append methods:

```python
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
        badge = self.page.text_content("#boardBadge")
        self.page.wait_for_timeout(300)
        # badge menunggu turun ke 0 setelah refresh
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
```

- [ ] **Step 2: Jalankan, pastikan gagal**

Run: `python3 -m unittest discover -s app/tests -p 'ui_*.py' -v`
Expected: 5 metode baru FAIL (`#approveTaskBtn` tidak ditemukan).

- [ ] **Step 3: Implementasikan aksi dan kesegaran**

1. CSS additions (append near task CSS):

```css
  .task-actions{display:flex;gap:8px;flex-wrap:wrap;margin:16px 0 4px}
  .approve-btn{background:var(--accent-fill);color:#fff;border:1px solid var(--accent-fill);border-radius:8px;padding:0 18px;min-height:44px;font-weight:600}
  .reject-btn{background:var(--panel);color:var(--danger);border:1px solid var(--danger);border-radius:8px;padding:0 18px;min-height:44px;font-weight:600}
  .reject-form{margin-top:12px}
  .reject-form label{display:block;font-size:13px;color:var(--muted-strong);margin-bottom:6px}
  .reject-form textarea{width:100%;border:1px solid var(--line-strong);border-radius:10px;background:var(--panel2);color:var(--text);padding:10px 12px;font:inherit;min-height:44px}
  .form-error{color:var(--danger);font-size:13px;margin:8px 0 0}
  .ghost-btn{background:var(--panel2);color:var(--text);border:1px solid var(--line-strong);border-radius:8px;padding:0 16px;min-height:44px}
  .task-actions button:disabled{opacity:.55}
```

2. In `renderTaskDetail`, after setting innerHTML and before `loadTaskAudit(task.code);`, insert call `renderTaskActions(task);`.

3. Add JS:

```javascript
function toggleRejectForm(show){
  const form = $("rejectForm");
  if (!form) return;
  form.hidden = !show;
  if (show) { $("rejectReason").focus(); }
  else { const e = $("rejectError"); if (e) e.hidden = true; }
}
function renderTaskActions(task){
  const box = $("taskActions");
  if (!box) return;
  box.innerHTML = "";
  if (task.status !== "menunggu_persetujuan") return;
  box.innerHTML = `
    <div class="task-actions">
      <button type="button" class="approve-btn" id="approveTaskBtn">Setujui</button>
      <button type="button" class="reject-btn" id="rejectTaskBtn">Tolak</button>
    </div>
    <p id="taskActionError" class="form-error" hidden></p>
    <div id="rejectForm" class="reject-form" hidden>
      <label for="rejectReason">Alasan penolakan (wajib)</label>
      <textarea id="rejectReason" rows="3" placeholder="Tulis alasan penolakan"></textarea>
      <p id="rejectError" class="form-error" hidden>Alasan wajib diisi.</p>
      <div class="task-actions">
        <button type="button" class="reject-btn" id="confirmRejectBtn">Kirim tolakan</button>
        <button type="button" class="ghost-btn" id="cancelRejectBtn">Batal</button>
      </div>
    </div>`;
  $("approveTaskBtn").onclick = approveCurrentTask;
  $("rejectTaskBtn").onclick = () => toggleRejectForm(true);
  $("cancelRejectBtn").onclick = () => toggleRejectForm(false);
  $("confirmRejectBtn").onclick = submitReject;
}
function setActionsBusy(busy){
  ["approveTaskBtn","rejectTaskBtn","confirmRejectBtn"].forEach(id => {
    const el = $(id); if (el) el.disabled = busy;
  });
}
async function approveCurrentTask(){
  const task = boardState.tasks.find(t => t.code === boardState.selectedCode);
  if (!task) return;
  setActionsBusy(true);
  try {
    const updated = await api("/tasks/" + encodeURIComponent(task.code) + "/approve",
      {method:"POST", body: JSON.stringify({})});
    await loadTasks(false);
    renderTaskDetail(updated);
    await updateBoardBadge();
  } catch (e) {
    const err = $("taskActionError");
    if (err) {
      err.textContent = String(e.message).includes("409")
        ? "Tugas ini sudah berubah. Memuat ulang data terbaru."
        : "Hub menolak permintaan ini. Coba lagi.";
      err.hidden = false;
    }
    await loadTasks(false);
  } finally { setActionsBusy(false); }
}
async function submitReject(){
  const task = boardState.tasks.find(t => t.code === boardState.selectedCode);
  if (!task) return;
  const reason = $("rejectReason").value.trim();
  if (!reason) { $("rejectError").hidden = false; return; }
  $("rejectError").hidden = true;
  setActionsBusy(true);
  try {
    const updated = await api("/tasks/" + encodeURIComponent(task.code) + "/reject",
      {method:"POST", body: JSON.stringify({reason})});
    await loadTasks(false);
    renderTaskDetail(updated);
    await updateBoardBadge();
  } catch (e) {
    const err = $("taskActionError");
    if (err) { err.textContent = "Hub menolak penolakan ini. Periksa alasan lalu coba lagi."; err.hidden = false; }
  } finally { setActionsBusy(false); }
}
```

4. Freshness wiring: extend `handleEvent` with board refreshes (insert at the top of the function body):

```javascript
  if (ev.type === "task.created" || ev.type === "task.updated" ||
      ev.type === "decision.created" || ev.type === "decision.resolved") {
    updateBoardBadge();
    if (currentView === "board") loadTasks(false);
  }
```

(place before the existing if/else chain; `decision.created` still also calls `addDecision` via the existing branch below, so do not return early.)

5. Polling board: inside `start()`, after the existing messages `setInterval` line, add:

```javascript
setInterval(()=>{ if(currentView!=="board" || document.hidden) return; loadTasks(false); },15000);
```

`loadTasks(false)` in the catch path only shows the stale row when `loaded` is true, and the error view on first load, per Task 3.

- [ ] **Step 4: Jalankan test**

Run: `python3 -m unittest discover -s app/tests -p 'ui_*.py' -v`
Expected: 15 tests PASS (10 lama + 5 baru).
Run: `python3 -m unittest discover -s watcher -p 'test_*.py' -v` Expected: 2 tests PASS (watcher tidak tersentuh).

- [ ] **Step 5: Commit**

```bash
git add app/ui/index.html app/tests/ui_app_v2_test.py
git commit -m "feat(app-v2): aksi setujui dan tolak tugas dari papan"
```

---

### Task 6: Routing UX Ruang Tim (Chips, Badge, Warna Author)

**Files:**
- Modify: `app/ui/index.html` (HTML chips di roomView, CSS chips/badge, `addMessage`, filter JS, hapus field author di `send`)
- Test: `app/tests/ui_app_v2_test.py` (tambah 5 metode; ubah fixture pesan default bila perlu lewat `server.state` per test)

**Interfaces:**
- Consumes: `AGENTS`, struktur `.msg` dari `addMessage`, payload `m.recipients` (Task 2 core).
- Produces: `recipientFilter` (string), `applyRecipientFilter()`, DOM `#recipientChips`, `#filterEmpty`; setiap elemen `.msg` memiliki `dataset.recipients` (JSON string). `send()` tidak lagi mengirim field `author`.

- [ ] **Step 1: Tambahkan test routing yang gagal**

Append methods (each starts from page load; the stub default message has `recipients: []`, these tests replace `server.state["messages"]` before reload by navigating again, via helper `self._reload_with_messages(messages)` that sets state, calls `self.page.goto(self.base + "/")`, and waits for app visible):

```python
    def _reload_with_messages(self, messages):
        self.server.state["messages"] = messages
        self.page.goto(self.base + "/")
        self.page.wait_for_selector("#app:not([hidden])")
        self.page.wait_for_selector(".msg")

    def _msg(self, id, author, body, recipients):
        return {"id": id, "room": "tim", "author": author, "body": body,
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

    def test_empty_filter_state(self):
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
```

- [ ] **Step 2: Jalankan, pastikan gagal**

Run: `python3 -m unittest discover -s app/tests -p 'ui_*.py' -v`
Expected: 5 metode baru FAIL (`#recipientChips` belum ada).

- [ ] **Step 3: Implementasikan chips, filter, badge, warna author, dan bersih author**

1. HTML: inside `#roomView`, directly after `.room-head` div and before `#messages`, add:

```html
    <div class="chips recipient-chips" id="recipientChips" role="group" aria-label="Filter penerima pesan"></div>
```

And inside `#messages` container, after the existing `#empty` div, add `<div class="empty" id="filterEmpty" hidden>Tidak ada pesan untuk filter penerima ini.</div>`.

2. CSS additions:

```css
  .recipient-chips{padding:10px 18px 0}
  .msg .recipients{font-size:12px;margin-left:8px}
  .msg .recipients .rcpt{font-weight:600}
```

3. Replace the meta line construction in `addMessage` (currently builds `<div class="meta"><b>${esc(m.author)}</b> · ${time}</div>`) with recipient-aware rendering. Replace that template segment with:

```javascript
  const recipients = Array.isArray(m.recipients) ? m.recipients : [];
  el.dataset.recipients = JSON.stringify(recipients);
  const rcptHtml = recipients.length
    ? `<span class="recipients">→ ${recipients.map(r => {
        const label = r === "semua" ? "@semua" : (r === "owner" ? "owner" : "@" + r);
        const style = AGENTS.some(a => a[0] === r) ? ` style="color:var(--${esc(r)})"` : "";
        return `<span class="rcpt"${style}>${esc(label)}</span>`;
      }).join(" ")}</span>`
    : "";
  const authorStyle = AGENTS.some(a => a[0] === m.author) ? ` style="color:var(--${esc(m.author)})"` : "";
  el.innerHTML =
    `<div class="meta"><b${authorStyle}>${esc(m.author)}</b> · ${time}${rcptHtml}</div>` +
```

(rest of the existing template unchanged). After `appendChild`/`scrollTop` in `addMessage`, call `applyRecipientFilter();` so late messages obey the active filter.

4. Add filter JS (place right after `addDecision`; it must be defined at top level before `start()` runs addMessage calls at runtime, and `start` is invoked at file end):

```javascript
let recipientFilter = "all";
function renderRecipientChips(){
  const items = [["all","Semua"],["semua","@semua"],["owner","Owner"],
                 ...AGENTS.map(([id, name]) => [id, name])];
  $("recipientChips").innerHTML = items.map(([v, label]) =>
    `<button type="button" data-value="${v}" aria-pressed="${recipientFilter === v}">${esc(label)}</button>`).join("");
  $("recipientChips").querySelectorAll("button").forEach(btn => {
    btn.onclick = () => { recipientFilter = btn.dataset.value; renderRecipientChips(); applyRecipientFilter(); };
  });
}
function applyRecipientFilter(){
  let visible = 0, total = 0;
  document.querySelectorAll("#messages .msg").forEach(el => {
    total++;
    let rec = [];
    try { rec = JSON.parse(el.dataset.recipients || "[]"); } catch (e) { rec = []; }
    const isAgentChip = recipientFilter !== "all" && recipientFilter !== "owner" && recipientFilter !== "semua";
    const show = recipientFilter === "all"
      || rec.includes(recipientFilter)
      || (isAgentChip && rec.includes("semua"));
    el.hidden = !show;
    if (show) visible++;
  });
  const fe = $("filterEmpty");
  if (fe) fe.hidden = !(total > 0 && visible === 0);
}
renderRecipientChips();
```

5. In `send()`, remove the `author: "sofyan",` field from the JSON body (keep `body`, `reply_to`, `attachment_id`).

- [ ] **Step 4: Jalankan test**

Run: `python3 -m unittest discover -s app/tests -p 'ui_*.py' -v`
Expected: 20 tests PASS (15 lama + 5 baru).

- [ ] **Step 5: Commit**

```bash
git add app/ui/index.html app/tests/ui_app_v2_test.py
git commit -m "feat(app-v2): chips filter penerima, badge, dan warna author"
```

---

### Task 7: Autocomplete @Mention di Composer

**Files:**
- Modify: `app/ui/index.html` (HTML menu di composer, CSS menu, JS autocomplete)
- Test: `app/tests/ui_app_v2_test.py` (tambah 5 metode)

**Interfaces:**
- Consumes: `AGENTS`, `$`, existing textarea `#input`, keydown Enter-to-send handler lama (autocomplete menyela hanya saat menu terbuka).
- Produces: `mentionState`, `updateMentionMenu()`, `closeMentionMenu()`, `selectMention(item)`; elemen `#mentionMenu` (`ul[role=listbox]`) dan opsi `li[role=option]` dengan id `mention-opt-<agent_id>` plus `mention-opt-semua`.

- [ ] **Step 1: Tambahkan test autocomplete yang gagal**

Append methods:

```python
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
```

- [ ] **Step 2: Jalankan, pastikan gagal**

Run: `python3 -m unittest discover -s app/tests -p 'ui_*.py' -v`
Expected: 5 metode baru FAIL (`#mentionMenu` belum ada).

- [ ] **Step 3: Implementasikan autocomplete**

1. HTML: wrap the composer row: change `<div class="composer">` content so the textarea column is positioned. Exact edit: give `.composer` `position:relative` via CSS, and insert before `.composer-row`:

```html
      <ul id="mentionMenu" class="mention-menu" role="listbox" aria-label="Saran mention" hidden></ul>
```

2. CSS additions:

```css
  .composer{position:relative}
  .mention-menu{position:absolute;left:16px;right:16px;bottom:100%;margin:0 0 6px;padding:6px;
    list-style:none;background:var(--panel);border:1px solid var(--line-strong);border-radius:12px;z-index:30}
  .mention-menu li{padding:0 12px;min-height:44px;display:flex;align-items:center;gap:8px;border-radius:8px;cursor:pointer}
  .mention-menu li[aria-selected="true"]{background:var(--panel2)}
  .mention-menu .mt-id{color:var(--text);font-weight:600}
  .mention-menu .mt-sub{color:var(--muted);font-size:12px}
```

3. JS (place after the `send` function and before `$("sendBtn").onclick...` wiring; the Enter-to-send keydown handler must check the menu first, handled inside the new keydown listener registered before the old one? Order: register the autocomplete keydown listener on the textarea in this task's code; the existing keydown listener (Enter without shift sends) is registered earlier in file order and would fire first. To guarantee precedence, in this task also edit the existing send keydown handler to early-return when the menu is open: replace its body with the version below.)

```javascript
const mentionState = {open:false, items:[], active:0, start:0};
const MENTION_ITEMS = [
  {id:"semua", label:"@semua", sub:"semua agent"},
  ...AGENTS.map(([id, name, role]) => ({id, label:"@" + id, sub:`${name} · ${role}`})),
];
function closeMentionMenu(){
  mentionState.open = false;
  $("mentionMenu").hidden = true;
  $("input").removeAttribute("aria-activedescendant");
  $("input").setAttribute("aria-expanded", "false");
}
function updateMentionMenu(){
  const ta = $("input");
  const upto = ta.value.slice(0, ta.selectionStart);
  const m = upto.match(/@([A-Za-z0-9_-]*)$/);
  const prev = m ? upto[upto.length - m[0].length - 1] : null;
  if (!m || (prev && /[A-Za-z0-9]/.test(prev))) { closeMentionMenu(); return; }
  const q = m[1].toLowerCase();
  const items = MENTION_ITEMS.filter(it =>
    it.id.includes(q) || it.label.toLowerCase().includes(q));
  if (!items.length) { closeMentionMenu(); return; }
  mentionState.open = true;
  mentionState.items = items;
  mentionState.start = ta.selectionStart - m[0].length;
  mentionState.active = 0;
  const menu = $("mentionMenu");
  menu.innerHTML = items.map((it, i) =>
    `<li id="mention-opt-${it.id}" role="option" aria-selected="${i === 0}">
       <span class="mt-id" style="color:var(--${it.id === "semua" ? "text" : it.id})">${esc(it.label)}</span>
       <span class="mt-sub">${esc(it.sub)}</span>
     </li>`).join("");
  menu.hidden = false;
  menu.querySelectorAll("li").forEach((li, i) => {
    li.addEventListener("mousedown", e => { e.preventDefault(); selectMention(items[i]); });
  });
  ta.setAttribute("aria-expanded", "true");
  ta.setAttribute("aria-controls", "mentionMenu");
  ta.setAttribute("aria-activedescendant", "mention-opt-" + items[0].id);
}
function selectMention(item){
  const ta = $("input");
  const before = ta.value.slice(0, mentionState.start);
  const after = ta.value.slice(ta.selectionStart);
  ta.value = before + "@" + item.id + " " + after;
  const caret = before.length + item.id.length + 2;
  ta.focus();
  ta.setSelectionRange(caret, caret);
  closeMentionMenu();
}
$("input").addEventListener("input", updateMentionMenu);
$("input").addEventListener("keydown", e => {
  if (!mentionState.open) return;
  const items = mentionState.items;
  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    e.preventDefault();
    mentionState.active = (mentionState.active + (e.key === "ArrowDown" ? 1 : -1) + items.length) % items.length;
    $("mentionMenu").querySelectorAll("li").forEach((li, i) => li.setAttribute("aria-selected", String(i === mentionState.active)));
    $("input").setAttribute("aria-activedescendant", "mention-opt-" + items[mentionState.active].id);
  } else if (e.key === "Enter" || e.key === "Tab") {
    e.preventDefault();
    selectMention(items[mentionState.active]);
  } else if (e.key === "Escape") {
    e.preventDefault();
    e.stopPropagation();
    closeMentionMenu();
  }
});
$("input").addEventListener("blur", () => setTimeout(closeMentionMenu, 120));
```

Edit the existing send keydown handler to check menu state first:

```javascript
$("input").addEventListener("keydown", e => {
  if (mentionState.open) return;
  if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); $("sendBtn").click(); }
});
```

Note on listener order: both listeners are on the same element; listeners run in registration order. The send handler (registered earlier in the file) now early-returns when open, and the autocomplete handler then calls `preventDefault` for Enter/Tab, so no send happens. The document-level Escape handler (panel close) only fires on bubble; the textarea handler calls `stopPropagation` for Escape when open, so the panel stays open.

Also set `role="combobox"` and initial `aria-expanded="false"` attributes on the textarea in HTML: add `role="combobox" aria-expanded="false" aria-controls="mentionMenu"` to the existing `<textarea id="input">` tag.

- [ ] **Step 4: Jalankan test dan sintaks**

Run: `python3 -m unittest discover -s app/tests -p 'ui_*.py' -v` Expected: 25 tests PASS.
Run: `python3 -c 'import re,pathlib; s=pathlib.Path("app/ui/index.html").read_text(); pathlib.Path("/tmp/app-v2.js").write_text(re.search(r"<script>(.*)</script>", s, re.S).group(1))' && node --check /tmp/app-v2.js` Expected: exit 0.

- [ ] **Step 5: Commit**

```bash
git add app/ui/index.html app/tests/ui_app_v2_test.py
git commit -m "feat(app-v2): autocomplete mention dengan keyboard penuh"
```

---

### Task 8: Verifikasi Akhir, Bukti, dan Delivery Gate

**Files:**
- Modify: `app/ui/index.html` (hanya perbaikan kecil bila test menemukan cacat)
- Test: `app/tests/ui_app_v2_test.py` (tambah 2 metode: lebar viewport, reduced motion)
- Create: `app/tests/app-v2-verification.md` (laporan bukti)

**Interfaces:**
- Consumes: seluruh hasil Task 1-7; `contrast_gate.py`.
- Produces: laporan verifikasi tercommit. Tidak ada antarmuka kode baru.

- [ ] **Step 1: Tambahkan test lebar dan reduced-motion yang gagal**

Append methods:

```python
    def test_no_horizontal_overflow_widths(self):
        for w in [320, 390, 768, 1024, 1280, 1440]:
            self.page.set_viewport_size({"width": w, "height": 900})
            self.page.click("#navBoardBtn")
            self.page.wait_for_selector("#boardView:not([hidden])")
            over_room = self.page.evaluate("document.documentElement.scrollWidth <= document.documentElement.clientWidth + 1")
            assert over_room, f"overflow horizontal di lebar {w} (view board)"
            self.page.click("#navRoomBtn")
            over_board = self.page.evaluate("document.documentElement.scrollWidth <= document.documentElement.clientWidth + 1")
            assert over_board, f"overflow horizontal di lebar {w} (view ruang)"

    def test_reduced_motion_disables_transitions(self):
        self.page.emulate_media(reduced_motion="reduce")
        dur = self.page.evaluate("getComputedStyle(document.querySelector('#sendBtn')).transitionDuration")
        assert dur in ("0s", "0.01ms", "0s, 0s, 0s"), dur
```

- [ ] **Step 2: Jalankan, pastikan gagal pada bagian yang memang belum benar**

Run: `python3 -m unittest discover -s app/tests -p 'ui_*.py' -v`
Expected: metode lebar/reduced-motion FAIL bila masih ada overflow atau transisi belum mati (perbaiki di Step 3, lalu metode menjadi hijau; bila langsung hijau, Step 3 hanya menulis laporan).

- [ ] **Step 3: Perbaiki cacat yang ditemukan, lalu tulis laporan bukti**

Fix any failures with minimal edits to `app/ui/index.html` only (token CSS, media query, or the specific rule involved). Then re-run until green.

Create `app/tests/app-v2-verification.md` with these sections filled from actual command output (no pre-filled claims):

```markdown
# Verifikasi App V2

Tanggal run: <tanggal aktual>
Commit yang diverifikasi: <sha>

## Kontras (python3 app/tests/contrast_gate.py)
<tempel output lengkap>

## Test UI (python3 -m unittest discover -s app/tests -p 'ui_*.py' -v)
<tempel ringkasan jumlah test dan hasil>

## Test watcher lama (python3 -m unittest discover -s watcher -p 'test_*.py' -v)
<tempel ringkasan>

## Click-through (Playwright, stub hub lokal)
- Nav Ruang tim/Papan tugas berganti view: <bukti nama test>
- Chips status dan assignee menyaring: <bukti>
- Detail membuka meta, riwayat, audit terkait: <bukti>
- Setujui mengubah status dan badge: <bukti>
- Tolak tanpa alasan ditolak inline; dengan alasan tersimpan: <bukti>
- Konflik 409 menampilkan pesan dan refresh: <bukti>
- Event WS task.updated me-refresh board: <bukti>
- Chips penerima termasuk broadcast dan state kosong: <bukti>
- Autocomplete Enter/Tab/panah/Escape/klik dan non-trigger email: <bukti>
- Kirim pesan tanpa field author: <bukti>

## Delivery Gate antislop (mode DURING)
<blok Hard Gate, Purpose-Gate, Liveliness, Craftsmanship dengan PASS/FAIL dan bukti per baris>
```

Fill every placeholder angle-bracket item from the real run output of this task; an item that cannot be filled honestly is reported as not verified with its reason (for example panel Muse di browser).

- [ ] **Step 4: Jalankan seluruh suite verifikasi**

Run: `python3 app/tests/contrast_gate.py`
Expected: `KONTRAST GATE PASS` (22 pasangan diukur: 21 dari daftar PAIRS ditambah teks putih di accent-fill).
Run: `python3 -m unittest discover -s app/tests -p 'ui_*.py' -v`
Expected: **27 tests PASS** (Task 2: 2, Task 3: 5, Task 4: 3, Task 5: 5, Task 6: 5, Task 7: 5, Task 8: 2).
Run: `python3 -m unittest discover -s watcher -p 'test_*.py' -v`
Expected: 2 tests PASS.
Run: `python3 -c 'import re,pathlib; s=pathlib.Path("app/ui/index.html").read_text(); pathlib.Path("/tmp/app-v2.js").write_text(re.search(r"<script>(.*)</script>", s, re.S).group(1))' && node --check /tmp/app-v2.js`
Expected: exit 0.
Run: `git diff --stat bd75bca..HEAD -- hub watcher app/src-tauri`
Expected: output kosong (tidak ada perubahan backend oleh App V2 sejak base Hub V2 `bd75bca`; `git log --oneline bd75bca..HEAD` hanya berisi commit App V2).

- [ ] **Step 5: Commit**

```bash
git add app/ui/index.html app/tests/ui_app_v2_test.py app/tests/app-v2-verification.md
git commit -m "test(app-v2): verifikasi akhir, bukti kontras dan click-through"
```

---

## Self-Review Plan (diisi penulis plan sebelum handoff)

Checklist ini dijalankan penulis plan pada draf plan, bukan oleh executor:

1. **Cakupan spec**: Bagian 2 spec → Task 1. Bagian 3 → Task 2 (+ heading di Task 2). Bagian 4 → Task 3 (list/filter/badge/state), Task 4 (detail/riwayat/audit), Task 5 (aksi/kesegaran). Bagian 5 → Task 6 (chips/badge/warna) dan Task 7 (autocomplete), `send` tanpa author di Task 6. Bagian 6 → tersebar (Task 1 motion/fokus/kursor, Task 2 heading, Task 4 label tolak, Task 7 keyboard). Bagian 7 → Task 8 (+ gate kontras Task 1). Bagian 8 → tidak ada task yang menyentuhnya. Bagian 9 → kriteria di Task 8 Step 4 dan commit per task.
2. **Placeholder**: tidak ada placeholder penundaan di kode yang diinstruksikan. Satu-satunya teks bersudut adalah template laporan Task 8 yang memang diisi dari output run aktual (langkah verifikasi, bukan kode yang ditunda).
3. **Konsistensi nama**: `boardState`, `loadTasks`, `renderTaskList`, `selectTask`, `renderTaskDetail`, `renderTaskActions`, `applyRecipientFilter`, `recipientFilter`, id DOM, dan token CSS diperiksa silang antar-task.
4. **Hitung test**: Task 2 membuat 2, Task 3 menambah 5 (total 7), Task 4 menambah 3 (10), Task 5 menambah 5 (15), Task 6 menambah 5 (20), Task 7 menambah 5 (25), Task 8 menambah 2 (27). Gate kontras mengukur 22 pasangan (21 entri PAIRS + teks putih di accent-fill).
5. **Urutan dependensi**: Task 1 berdiri sendiri (reskin tanpa perilaku baru diuji gate kontras). Task 2 membuat harness dan kerangka view. Task 3 mengisi data kecuali detail (stub `selectTask` sementara diganti penuh Task 4). Task 5 mengisi `#taskActions` yang sengaja kosong dari Task 4.
