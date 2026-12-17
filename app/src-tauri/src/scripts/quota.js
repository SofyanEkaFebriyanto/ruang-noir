// Adaptasi dari muse-workspace (host/src/scripts/quota.js).
// Panggilan pertama memulai pembacaan; panggil lagi sampai `pending` bernilai false.
(() => {
  const st = (window.__rnQuota ||= { running: false, result: null });
  if (st.result) {
    const done = st.result;
    st.result = null;
    return JSON.stringify(done);
  }
  if (st.running) return JSON.stringify({ ok: true, pending: true });
  st.running = true;

  const ACTION = /createServerReference\)?\("([0-9a-f]{32,64})"[^)]*"fetchSubscriptionAction"\)/;
  const PRELOAD = /\.A\((\d+)\)\.then\(\(\{preloadHatchSettingsData\b/;
  const scan = async () => {
    const found = { action: null, preload: null, scripts: 0 };
    for (const s of document.querySelectorAll('script[src*="/_next/static/"]')) {
      found.scripts++;
      const src = await fetch(s.src, { cache: 'force-cache' }).then((r) => r.text()).catch(() => '');
      found.action ||= src.match(ACTION)?.[1] ?? null;
      found.preload ||= src.match(PRELOAD)?.[1] ?? null;
      if (found.action) break;
    }
    return found;
  };
  const loadChunk = async (id) => {
    const tp = globalThis.TURBOPACK;
    if (!tp || typeof tp.push !== 'function') return;
    let ctx = null;
    tp.push(['__rn_init__', 999999991, (c) => { ctx = c; }]);
    tp.push(['__rn_run__', { otherChunks: [], runtimeModuleIds: [999999991] }]);
    if (ctx && typeof ctx.A === 'function') await ctx.A(Number(id)).catch(() => {});
  };
  const findUsage = (node, depth = 0) => {
    if (!node || typeof node !== 'object' || depth > 10) return null;
    const u = node.usage;
    if (u && typeof u === 'object' && ('state' in u || 'percentUsed' in u || 'percent_used' in u || 'quotaStatus' in u || 'quota_status' in u)) return node;
    for (const v of Object.values(node)) {
      const hit = findUsage(v, depth + 1);
      if (hit) return hit;
    }
    return null;
  };
  const percent = (n) => (Number.isFinite(n) ? Math.max(0, Math.min(100, Math.round(n))) : null);
  const text = (...values) => values.find((v) => typeof v === 'string' && v.trim())?.trim() ?? null;
  const map = (s) => {
    const u = s.usage;
    const status = u.quotaStatus ?? u.quota_status;
    const unlimited = u.state === 'UNLIMITED';
    const used = unlimited ? 0 : status === 'DEPLETED' ? 100 : percent(u.percentUsed ?? u.percent_used);
    const reset = u.resetsAt ?? u.resets_at;
    const total = s.topupTotal ?? s.topup_total;
    const left = s.topupBalance ?? s.topup_balance;
    return {
      planLabel: text(s.usageRowLabel, s.usage_row_label, s.tier?.name) ?? 'Paket Muse',
      planValue: text(s.usageRowValueLabel, s.usage_row_value_label) ?? (unlimited ? 'Tanpa batas' : used === null ? 'Tidak diketahui' : `Terpakai ${used}%`),
      planUsedPercent: used,
      resetText: text(s.statusSubtitle, s.usageRowFooter) ??
        (typeof reset === 'number' && reset > 1e9 ? 'Reset ' + new Date(reset > 1e11 ? reset : reset * 1000).toLocaleDateString('id-ID', { day: 'numeric', month: 'long' }) : null),
      extraValue: text(s.topupRowValueLabel, s.topup_row_value_label),
      extraUsedPercent: total > 0 && typeof left === 'number' ? percent(((total - left) / total) * 100) : null,
    };
  };

  (async () => {
    const auth = await fetch('/api/auth/check', { method: 'POST', credentials: 'include', cache: 'no-store' });
    if (auth.status === 401 || auth.status === 403) return { ok: true, loggedIn: false };
    if (!auth.ok) return { ok: false, error: `auth ${auth.status}` };
    let found = await scan();
    if (!found.action && found.preload) {
      await loadChunk(found.preload);
      found = await scan();
    }
    const where = `${found.scripts} skrip, aksi ${Boolean(found.action)}, pramuat ${Boolean(found.preload)}`;
    if (!found.action) return { ok: false, loggedIn: true, error: `aksi kuota tidak ditemukan (${where})` };
    const res = await fetch(location.pathname, {
      method: 'POST',
      credentials: 'include',
      headers: { 'Next-Action': found.action, Accept: 'text/x-component', 'Content-Type': 'text/plain;charset=UTF-8' },
      body: JSON.stringify([{ includeAgreement: true }]),
    });
    const body = await res.text();
    for (const line of body.split('\n')) {
      const json = line.slice(line.indexOf(':') + 1);
      if (!/^[[{]/.test(json)) continue;
      try {
        const usage = findUsage(JSON.parse(json));
        if (usage) return { ok: true, loggedIn: true, ...map(usage) };
      } catch (_) { /* baris bukan JSON */ }
    }
    return { ok: false, loggedIn: true, error: `kuota tidak terbaca (HTTP ${res.status}, ${where})` };
  })()
    .catch((e) => ({ ok: false, error: String(e?.message ?? e) }))
    .then((r) => { st.result = { pending: false, ...r }; st.running = false; });
  return JSON.stringify({ ok: true, pending: true });
})();
