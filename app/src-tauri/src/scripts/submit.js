// Adaptasi dari muse-workspace (host/src/scripts/submit.js).
// Hanya mencari tombol kirim di sekitar kotak pesan agar tombol lain tidak terpencet.
(() => {
  const el = [...document.querySelectorAll('textarea, [contenteditable="true"], [role="textbox"]')]
    .filter((e) => e.getBoundingClientRect().width >= 80)
    .sort((a, b) => b.getBoundingClientRect().bottom - a.getBoundingClientRect().bottom)[0];
  if (!el) return JSON.stringify({ ok: false, error: 'kotak pesan tidak ditemukan' });

  let box = el.parentElement;
  for (let i = 0; box && i < 7; i++, box = box.parentElement) {
    const btn = box.querySelector(
      'button[aria-label*="Send" i], button[aria-label*="Kirim" i], button[data-testid*="send" i], button[type="submit"]'
    );
    if (!btn) continue;
    if (btn.disabled) return JSON.stringify({ ok: false, error: 'tombol kirim belum aktif' });
    btn.click();
    return JSON.stringify({ ok: true });
  }
  return JSON.stringify({ ok: false, error: 'tombol kirim tidak ditemukan' });
})();
