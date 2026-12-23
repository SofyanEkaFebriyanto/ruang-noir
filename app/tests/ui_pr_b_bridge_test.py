import pathlib, unittest
from playwright.sync_api import sync_playwright

INDEX = pathlib.Path(__file__).resolve().parent.parent / "ui" / "index.html"
OUT = pathlib.Path(__file__).resolve().parent.parent.parent / "out-pr-b-qc"

MOCK = """
window.__rnCalls = [];
window.__rnWakeReply = 'dispatched';
window.__rnEmit = null;
window.__TAURI__ = {
  core: { invoke: async (cmd, args) => {
    window.__rnCalls.push({ cmd, args });
    if (cmd === 'wake_agent') return window.__rnWakeReply;
    if (cmd === 'get_agents') return ['rakit','kulik'];
    return null;
  }},
  event: { listen: async (name, handler) => { window.__rnEmit = (payload) => handler({ payload }); } }
};
"""

class UiPrBBridgeTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.pw = sync_playwright().start()
        cls.browser = cls.pw.chromium.launch()
        OUT.mkdir(exist_ok=True)

    @classmethod
    def tearDownClass(cls):
        cls.browser.close(); cls.pw.stop()

    def open(self, width=1280, height=800):
        page = self.browser.new_page(viewport={"width": width, "height": height})
        errors = []
        page.on("pageerror", lambda e: errors.append(str(e)))
        page.add_init_script(MOCK)
        page.goto(INDEX.as_uri())
        page.wait_for_timeout(500)
        return page, errors

    def test_wake_now_args_and_status_flow(self):
        page, errors = self.open()
        page.click("[data-nav='chat']")
        page.fill("#chatInput", "cek hub sekarang")
        page.click("#wakeNowBtn")
        page.wait_for_timeout(200)
        calls = page.evaluate("window.__rnCalls.filter(c => c.cmd === 'wake_agent')")
        self.assertEqual(len(calls), 1)
        self.assertEqual(calls[0]["args"], {
            "agent": "rakit", "text": "cek hub sekarang",
            "autoOpen": True, "append": False,
        })
        # terkirim, draft belum dibersihkan sebelum panel lapor berhasil
        self.assertIn("terkirim", page.text_content("#wakeStatusPill"))
        self.assertEqual(page.input_value("#chatInput"), "cek hub sekarang")
        page.evaluate("window.__rnEmit({agent:'rakit',kind:'wake',data:{ok:true,stage:'submit'}})")
        page.wait_for_timeout(100)
        self.assertIn("berhasil", page.text_content("#wakeStatusPill"))
        self.assertEqual(page.input_value("#chatInput"), "")
        self.assertIn("Wake berhasil", page.text_content("[data-wake-for='rakit']"))
        page.screenshot(path=str(OUT / "desktop-1280x800-wake-berhasil.png"))
        self.assertEqual(errors, [])
        page.close()

    def test_wake_gagal_draft_utuh_dan_cooldown_menunggu(self):
        page, errors = self.open()
        page.click("[data-nav='chat']")
        page.fill("#chatInput", "draft penting")
        page.click("#wakeNowBtn")
        page.wait_for_timeout(150)
        page.evaluate("window.__rnEmit({agent:'rakit',kind:'wake',data:{ok:false,stage:'send',error:'kotak pesan sedang berisi draft pengguna'}})")
        page.wait_for_timeout(100)
        self.assertIn("gagal", page.text_content("#wakeStatusPill"))
        self.assertEqual(page.input_value("#chatInput"), "draft penting")
        page.screenshot(path=str(OUT / "desktop-1280x800-wake-gagal.png"))
        page.evaluate("window.__rnWakeReply = 'cooldown:7s'")
        page.click("#wakeNowBtn")
        page.wait_for_timeout(150)
        self.assertIn("menunggu cooldown", page.text_content("#wakeStatusPill"))
        self.assertEqual(errors, [])
        page.close()

    def test_auto_awake_ke_agent_benar_saja(self):
        page, errors = self.open()
        page.evaluate("""maybeWakeDesktopAgents({author:'sofyan',body:'@kulik cek riset',
          recipients:['kulik','owner','sofyan','semua']})""")
        page.wait_for_timeout(150)
        calls = page.evaluate("window.__rnCalls.filter(c => c.cmd === 'wake_agent')")
        self.assertEqual(len(calls), 1)
        self.assertEqual(calls[0]["args"]["agent"], "kulik")
        self.assertIn("@kulik", calls[0]["args"]["text"])
        # auto per agent mati: tidak dibangunkan
        page.evaluate("STATE.autoWakeAgents['kulik'] = false")
        page.evaluate("""maybeWakeDesktopAgents({author:'sofyan',body:'lagi',recipients:['kulik']})""")
        page.wait_for_timeout(150)
        calls = page.evaluate("window.__rnCalls.filter(c => c.cmd === 'wake_agent')")
        self.assertEqual(len(calls), 1)
        self.assertEqual(errors, [])
        page.close()

    def test_hasil_bridge_per_agent_tidak_nyasar(self):
        page, errors = self.open()
        page.evaluate("window.__rnEmit({agent:'rakit',kind:'probe',data:{loggedIn:true,working:true,needsApproval:false}})")
        page.evaluate("window.__rnEmit({agent:'kulik',kind:'quota',data:{ok:true,loggedIn:true,planLabel:'Pro',planValue:'Terpakai 20%',planUsedPercent:20,resetText:'Reset 3j'}})")
        page.evaluate("window.__rnEmit({agent:'kulik',kind:'tasks',data:{ok:true,tasks:[{title:'watcher hub',next:'21.40',paused:false}]}})")
        page.wait_for_timeout(150)
        page.click("[data-nav='pengaturan']")
        page.wait_for_timeout(150)
        hasil_rakit = page.text_content("#brResult")
        self.assertIn("@rakit · probe", hasil_rakit)
        self.assertNotIn("watcher hub", hasil_rakit)
        # pindah ke kulik: hasil kulik tampil, probe rakit tidak ikut
        page.evaluate("STATE.activeAgent='kulik'; renderAccounts(); renderDirectChat(); renderBridgeResult();")
        page.wait_for_timeout(100)
        hasil_kulik = page.text_content("#brResult")
        self.assertIn("@kulik · quota", hasil_kulik)
        self.assertIn("watcher hub", hasil_kulik)
        self.assertNotIn("@rakit", hasil_kulik)
        # kuota kulik terupdate dari bridge: 100-20=80
        self.assertEqual(page.evaluate("STATE.agents.find(a=>a.id==='kulik').quotaLeft"), 80)
        self.assertEqual(errors, [])
        page.close()

    def test_rnbridge_argumen_cocok_rust(self):
        page, errors = self.open()
        page.evaluate("""(async () => {
          await window.rnBridge.processAlertStep('rakit', true, false, [{id:'m1',mine:false,text:'halo'}]);
          await window.rnBridge.recordQuota('rakit', true, null);
          await window.rnBridge.readChat('rakit', 12);
        })()""")
        page.wait_for_timeout(200)
        calls = page.evaluate("window.__rnCalls")
        by_cmd = {c["cmd"]: c["args"] for c in calls}
        self.assertEqual(by_cmd["process_alert_step"], {
            "agent": "rakit", "working": True, "approval": False,
            "lines": [{"id": "m1", "mine": False, "text": "halo"}],
        })
        self.assertEqual(by_cmd["record_quota"], {"agent": "rakit", "loggedIn": True, "fresh": None})
        self.assertEqual(by_cmd["read_chat"], {"agent": "rakit", "limit": 12})
        self.assertEqual(errors, [])
        page.close()

    def test_mobile_390_tanpa_overflow(self):
        page, errors = self.open(390, 844)
        page.evaluate("go('chat')")
        page.wait_for_timeout(150)
        self.assertLessEqual(page.evaluate("document.documentElement.scrollWidth - innerWidth"), 0)
        page.screenshot(path=str(OUT / "mobile-390x844-chat.png"))
        self.assertEqual(errors, [])
        page.close()

if __name__ == "__main__":
    unittest.main()
