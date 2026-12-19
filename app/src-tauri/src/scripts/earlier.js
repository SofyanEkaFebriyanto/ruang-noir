// Menggulir ke pesan paling lama yang sudah dimuat, agar Muse memuat yang lebih lama lagi.
(() => {
  const log = document.querySelector('[role="log"]');
  if (!log) return JSON.stringify({ ok: false, error: 'area chat tidak ditemukan' });
  let box = log;
  while (box && !(box.scrollHeight > box.clientHeight + 4 && /auto|scroll/.test(getComputedStyle(box).overflowY))) box = box.parentElement;
  if (box) {
    // Area chat Muse terbalik: 0 adalah pesan terbaru, dan pesan lama berada di nilai negatif.
    const reversed = getComputedStyle(box).flexDirection === 'column-reverse' || box.scrollTop < 0;
    const oldest = reversed ? -box.scrollHeight : 0;
    const newest = reversed ? 0 : box.scrollHeight;
    box.scrollTop = __BOTTOM__ ? newest : oldest;
  }
  return JSON.stringify({ ok: true });
})()
