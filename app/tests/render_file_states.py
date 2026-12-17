"""Render state interaktif tray lampiran buat QC visual (desktop + 390).
Jalankan: python3 app/tests/render_file_states.py
Output: app/tests/screenshots/state-<nama>-<desktop|mobile-390>.png
"""
import pathlib, threading
from http.server import ThreadingHTTPServer
from playwright.sync_api import sync_playwright
from ui_app_v2_test import StubHandler, default_state

OUT = pathlib.Path(__file__).resolve().parent / "screenshots"
PNG = (OUT / "file-polish-mobile-390.png").read_bytes()

def main():
    server = ThreadingHTTPServer(("127.0.0.1", 0), StubHandler)
    base = f"http://127.0.0.1:{server.server_address[1]}"
    threading.Thread(target=server.serve_forever, daemon=True).start()
    with sync_playwright() as pw:
        browser = pw.chromium.launch()
        for label, vp in [("desktop", {"width": 1280, "height": 800}),
                          ("mobile-390", {"width": 390, "height": 800})]:
            def fresh():
                server.state = default_state()
                ctx = browser.new_context(viewport=vp)
                ctx.add_init_script(
                    f"localStorage.setItem('rn_hub', {base!r});"
                    "localStorage.setItem('rn_token', 'test-token')")
                page = ctx.new_page()
                page.goto(base + "/")
                page.wait_for_selector("#app:not([hidden])")
                return ctx, page
            def shot(page, name):
                page.screenshot(path=str(OUT / f"state-{name}-{label}.png"))
                ov = page.evaluate(
                    "() => document.documentElement.scrollWidth - innerWidth")
                print(name, label, "overflow", ov)
            # 1 tray siap kirim
            ctx, page = fresh()
            page.set_input_files("#fileInput", {"name": "render-owner-v2.png",
                "mimeType": "image/png", "buffer": PNG})
            page.wait_for_selector("#fileTray:not([hidden])")
            assert page.is_disabled("#sendBtn")
            shot(page, "tray-siap"); ctx.close()
            # 2 drag overlay
            ctx, page = fresh()
            page.evaluate("""() => {
              const dt = new DataTransfer();
              dt.items.add(new File(["halo"], "seret.txt", {type: "text/plain"}));
              document.querySelector("#roomView").dispatchEvent(
                new DragEvent("dragenter", {bubbles: true, dataTransfer: dt}));
            }""")
            page.wait_for_timeout(200)
            shot(page, "drag-overlay"); ctx.close()
            # 3 progress upload (stub lambat)
            ctx, page = fresh()
            server.state["slow_upload"] = True
            page.set_input_files("#fileInput", {"name": "laporan-besar.pdf",
                "mimeType": "application/pdf", "buffer": b"x" * 300000})
            page.wait_for_selector("#fileTray:not([hidden])")
            page.click("#fileSendBtn")
            page.wait_for_timeout(500)
            shot(page, "progress-upload"); ctx.close()
            # 4 error oversize
            ctx, page = fresh()
            page.evaluate("""() => {
              stageFile(new File([new Uint8Array(26 * 1024 * 1024)],
                "raksasa.zip", {type: "application/zip"}));
            }""")
            page.wait_for_selector("#attError:not([hidden])")
            shot(page, "error-oversize"); ctx.close()
            # 5 error upload gagal
            ctx, page = fresh()
            server.state["fail_upload"] = True
            page.set_input_files("#fileInput", {"name": "data.json",
                "mimeType": "application/json", "buffer": b"{}"})
            page.wait_for_selector("#fileTray:not([hidden])")
            page.click("#fileSendBtn")
            page.wait_for_selector("#attError:not([hidden])")
            shot(page, "error-upload"); ctx.close()
        browser.close()
    server.shutdown()

if __name__ == "__main__":
    main()
