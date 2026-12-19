// Panel yang sama dipakai untuk membuka obrolan utama dan memulai obrolan sampingan.
(() => {
  const action = '__ACTION__';
  const find = (id) => document.querySelector(`[data-testid="${id}"]`);
  if (document.querySelector('[data-testid="native-auth-access-pane"], input[type="password"]')) {
    return JSON.stringify({ ok: false, error: 'login belum selesai' });
  }
  // Obrolan utama selalu baris pertama di panel.
  const main = find('hatch-thread-row');
  if (action !== 'new' && main?.getAttribute('aria-current') === 'page') return JSON.stringify({ ok: true });
  const trigger = find('hatch-chat-switcher-trigger');
  // Panel bisa sudah terbuka saat daftar masih dimuat. Jangan menutupnya lagi.
  const loading = Boolean(find('hatch-side-chats-panel-loading') || find('hatch-side-chats-list-skeleton'));
  const panel = find('hatch-side-chats-panel-content');
  const compose = find('hatch-chat-compose');
  const open = loading || Boolean(panel || compose);
  // Tombol pertama belum punya data-testid. Obrolan utama bisa sudah berisi pesan.
  const search = find('hatch-chat-search-field');
  const query = search?.value ?? search?.querySelector('input')?.value ?? '';
  const first = !main && !loading && !query && panel && [...panel.querySelectorAll('button')]
    .find((b) => !b.disabled && /^(new side chat|obrolan sampingan baru)$/i.test(b.textContent.trim()));
  if (first) {
    if (action === 'new' || (action === 'open' && !window.__mwFirstSideChat)) {
      first.click();
      window.__mwFirstSideChat = true;
    }
    return JSON.stringify({ ok: true });
  }
  if (action === 'new' && compose && !loading && !compose.disabled) {
    compose.click();
    return JSON.stringify({ ok: true });
  }
  if (action !== 'new' && !main && !loading && compose && !query && !document.querySelector('[data-message-item]')) {
    return JSON.stringify({ ok: true });
  }
  if (action !== 'new' && main && Date.now() - (window.__mwMainAt ?? 0) > 2500) {
    main.click();
    window.__mwMainAt = Date.now();
  } else if (!main && trigger && !open && Date.now() - (window.__mwPanelAt ?? 0) > 2500) {
    trigger.click();
    window.__mwPanelAt = Date.now();
  }
  return JSON.stringify({ ok: false, loading, error: `obrolan belum terbuka (panel: ${open}, memuat: ${loading}, baris: ${Boolean(main)}, tombol: ${Boolean(trigger)})` });
})()
