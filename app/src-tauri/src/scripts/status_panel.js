// Di halaman sempit, panel status Muse menjadi lembar yang menutupi obrolan. Dipanggil berulang sampai `open` bernilai false.
(() => {
  const open = [...document.querySelectorAll('[role="dialog"][data-state="open"]')]
    .some((d) => [...d.querySelectorAll('button')].some((b) => /^(activity|aktivitas)$/i.test(b.getAttribute('aria-label') ?? '')));
  if (open) document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  return JSON.stringify({ open });
})()
