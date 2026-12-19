// --- Ekspor ---

function saveMarkdown(title, messages) {
  const when = new Date();
  const body = messages.map((m) => `**${m.name}**\n\n${m.text}`).join('\n\n---\n\n');
  const text = `# ${title}\n\nDiekspor dari muse-workspace pada ${when.toLocaleString('id-ID', { dateStyle: 'long', timeStyle: 'short' })}, ${messages.length} pesan.\n\n---\n\n${body}\n`;
  const day = `${when.getFullYear()}-${String(when.getMonth() + 1).padStart(2, '0')}-${String(when.getDate()).padStart(2, '0')}`;
  const link = h('a', { href: URL.createObjectURL(new Blob([text], { type: 'text/markdown' })), download: `${title.replace(/[\\/:*?"<>|]+/g, '-')} ${day}.md` });
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 60000);
  toast(`${messages.length} pesan diekspor.`);
}
async function exportAccount(a) {
  toast('Memuat seluruh obrolan. Obrolan panjang bisa perlu beberapa menit.');
  const { messages } = await api('POST', `/accounts/${a.id}/export`);
  if (!messages.length) return toast('Obrolan ini masih kosong.');
  saveMarkdown(a.alias, messages.map((m) => ({ name: m.role === 'user' ? 'Saya' : 'Muse', text: m.text })));
}
async function exportGroup(g) {
  const { group: full } = await api('GET', `/groups/${g.id}`);
  const messages = full.messages.filter((m) => m.status === 'done').map((m) => ({ name: m.summary ? `${m.name} (kesimpulan)` : m.name, text: m.text }));
  if (!messages.length) return toast('Grup ini masih kosong.');
  saveMarkdown(g.name, messages);
}
