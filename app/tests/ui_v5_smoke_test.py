import pathlib, unittest
from playwright.sync_api import sync_playwright

INDEX = pathlib.Path(__file__).resolve().parent.parent / "ui" / "index.html"

class UiV5SmokeTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.pw = sync_playwright().start()
        cls.browser = cls.pw.chromium.launch()
    @classmethod
    def tearDownClass(cls):
        cls.browser.close(); cls.pw.stop()
    def open(self, width=1280, height=900):
        page = self.browser.new_page(viewport={"width": width, "height": height})
        errors = []
        page.on("pageerror", lambda e: errors.append(str(e)))
        page.goto(INDEX.as_uri())
        page.wait_for_timeout(600)
        return page, errors
    def test_no_page_error_and_lightbox_wired(self):
        page, errors = self.open()
        self.assertEqual(errors, [])
        self.assertTrue(page.evaluate("!!document.getElementById('imgLightbox')"))
        self.assertTrue(page.evaluate("typeof hubApi === 'function' && typeof syncFromHub === 'function'"))
        page.close()
    def test_nav_views_switch(self):
        page, errors = self.open()
        for view in ["ruang", "chat", "grup", "pengaturan"]:
            page.click(f"[data-nav='{view}']")
            page.wait_for_timeout(80)
            self.assertTrue(page.evaluate(f"!document.getElementById('view-{view}').hidden"), view)
        self.assertEqual(errors, [])
        page.close()
    def test_mobile_no_horizontal_overflow(self):
        page, errors = self.open(390, 844)
        self.assertLessEqual(page.evaluate("document.documentElement.scrollWidth - innerWidth"), 0)
        self.assertEqual(errors, [])
        page.close()

if __name__ == "__main__":
    unittest.main()
