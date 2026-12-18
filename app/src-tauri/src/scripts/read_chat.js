// Adaptasi dari muse-workspace (host/src/scripts/read_chat.js).
// Membaca pesan terakhir, status working, dan pendingApproval dari sesi Muse.
(() => {
  const visible = (e) => e.getBoundingClientRect().width > 0 && (typeof e.checkVisibility !== 'function' || e.checkVisibility());
  const log = document.querySelector('[role="log"]');
  const loginPane = document.querySelector('[data-testid="native-auth-access-pane"], input[type="password"]');
  if (loginPane) return JSON.stringify({ ok: false, loggedIn: false });
  if (!log) {
    const editor = [...document.querySelectorAll('textarea, [contenteditable="true"]')]
      .some((e) => visible(e) && !e.disabled && !e.readOnly && !e.closest('[data-testid="hatch-side-chats-panel-content"]'));
    const emptyStart = editor && !document.querySelector('[data-message-item]') &&
      Boolean(document.querySelector('[data-testid="hatch-chat-switcher-trigger"], [data-testid="hatch-chat-compose"]'));
    return JSON.stringify({ ok: false, loggedIn: true, emptyStart, error: 'area chat tidak ditemukan' });
  }

  const textOf = (root) => {
    let out = '';
    let last = null;
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT);
    for (let n; (n = walker.nextNode());) {
      if (n.nodeType === Node.ELEMENT_NODE) {
        if (n.tagName === 'BR' && out) out += '\n';
        continue;
      }
      const p = n.parentElement;
      if (!n.nodeValue.trim() || p.closest('button, script, style, svg, [data-copy-exclude], [aria-hidden="true"]')) continue;
      const block = p.closest('pre, p, li, tr, h1, h2, h3, h4, h5, h6, blockquote, div');
      if (last && block !== last) out += '\n';
      out += n.nodeValue;
      last = block;
    }
    return out.trim().replace(/^(assistant|user) message:\s*/i, '');
  };

  const limit = __LIMIT__;
  const messages = [];
  for (const e of log.querySelectorAll('[data-message-item]')) {
    const text = textOf(e) || (e.querySelector('[data-hatch-thread-media], img') ? '[Gambar]' : '');
    if (text) {
      messages.push({
        id: e.dataset.messageId ?? '',
        mine: e.dataset.messageRole === 'user',
        text,
      });
    }
  }
  const hasBtn = (re) => [...document.querySelectorAll('button')]
    .some((b) => visible(b) && re.test((b.getAttribute('aria-label') ?? b.textContent).trim()));
  return JSON.stringify({
    ok: true,
    loggedIn: true,
    working: Boolean(
      [...document.querySelectorAll('[data-testid="hatch-composer-stop-button"]')].some(visible) ||
      [...log.querySelectorAll('[data-message-item]')].at(-1)?.querySelector('[aria-busy="true"]')
    ),
    pendingApproval: hasBtn(/^(allow|approve|izinkan|setujui)\b/i),
    lines: messages.slice(-limit),
  });
})();
