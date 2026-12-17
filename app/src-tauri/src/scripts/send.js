// Adaptasi dari muse-workspace (host/src/scripts/send.js).
// Mengisi kotak pesan Muse tanpa menimpa teks yang sedang diketik pengguna.
(() => {
  const payload = __TEXT__;
  const append = __APPEND__;
  const el = [...document.querySelectorAll('textarea, [contenteditable="true"], [role="textbox"]')]
    .filter((e) => !e.disabled && !e.readOnly && e.getBoundingClientRect().width >= 80)
    .sort((a, b) => b.getBoundingClientRect().bottom - a.getBoundingClientRect().bottom)[0];
  if (!el) return JSON.stringify({ ok: false, error: 'kotak pesan tidak ditemukan' });

  const old = (el.value ?? el.innerText ?? '').trim();
  if (old && !append) {
    return JSON.stringify({ ok: false, error: 'kotak pesan sedang berisi draft pengguna' });
  }

  el.focus();
  const text = append && old ? `${old}\n${payload}` : payload;
  if (el.tagName === 'TEXTAREA') {
    const setter = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')?.set;
    if (setter) setter.call(el, text);
    else el.value = text;
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
  } else {
    el.textContent = text;
    el.dispatchEvent(new InputEvent('input', { bubbles: true, data: text, inputType: 'insertText' }));
  }
  return JSON.stringify({ ok: true });
})();
