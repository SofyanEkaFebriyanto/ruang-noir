// Adaptasi dari muse-workspace (host/src/scripts/tasks.js).
// Membaca daftar tugas terjadwal aktif (cron/watcher) dari panel status Muse.
(() => {
  const find = (id) => document.querySelector(`[data-testid="${id}"]`);
  const st = (window.__rnTasks ||= { since: Date.now(), opened: false, clicked: 0 });
  const label = (e) => (e?.textContent ?? '').replace(/\s+/g, ' ').trim();
  const wait = (error) => JSON.stringify({ ok: false, error });
  const finish = (tasks) => {
    if (st.opened) find('hatch-status-panel-close')?.click();
    delete window.__rnTasks;
    return JSON.stringify({ ok: true, tasks });
  };
  const rows = (root) => [...root.querySelectorAll('span[title]')].map((name) => {
    let row = name.parentElement;
    while (row !== root && !row.querySelector('div')) row = row.parentElement;
    const details = [...row.querySelectorAll('span, div')].filter((e) => e !== name && !e.contains(name) && !e.children.length && label(e));
    const next = details.find((e) => e.tagName === 'SPAN');
    const repeat = details.find((e) => e.tagName === 'DIV');
    let heading = null;
    for (const h of root.querySelectorAll('h3')) {
      if (h.compareDocumentPosition(name) & Node.DOCUMENT_POSITION_FOLLOWING) heading = h;
    }
    const paused = /paused|dijeda/i.test(`${label(heading)} ${label(repeat)}`);
    return { title: name.title || label(name), next: label(next), repeat: paused ? '' : label(repeat), paused };
  });

  const dialog = [...document.querySelectorAll('[role="dialog"]')].find((d) => /scheduled|terjadwal/i.test(label(d.querySelector('h2'))));
  if (dialog && st.clicked) {
    const tasks = rows(dialog);
    if (!tasks.length && Date.now() - st.clicked < 4000) return wait('daftar tugas masih dimuat');
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    return finish(tasks);
  }
  const panel = find('hatch-status-panel-sliding-surface');
  if (!panel) {
    const handle = find('hatch-status-panel-open-drag-handle');
    if (!handle) return wait('panel status tidak ditemukan');
    if (!st.opened) {
      st.opened = true;
      const at = handle.getBoundingClientRect();
      const o = { bubbles: true, cancelable: true, clientX: at.left + 4, clientY: at.top + 20, pointerId: 1, isPrimary: true, button: 0 };
      for (const type of ['pointerdown', 'pointerup']) handle.dispatchEvent(new PointerEvent(type, o));
      handle.dispatchEvent(new MouseEvent('click', o));
    }
    return wait('panel status belum terbuka');
  }
  const section = [...panel.querySelectorAll('section')].find((s) => /scheduled|terjadwal/i.test(label(s.querySelector('h3'))));
  if (!section) return Date.now() - st.since > 6000 ? finish([]) : wait('bagian tugas belum tampil');
  const all = [...section.querySelectorAll('button')].filter((b) => !b.closest('h3') && !b.querySelector('span[title]')).at(-1);
  if (!all) return finish(rows(section));
  if (Date.now() - st.clicked > 3000) {
    st.clicked = Date.now();
    all.click();
  }
  return wait('daftar tugas belum terbuka');
})();
