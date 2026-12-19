// Jendela tersembunyi tidak menjalankan requestAnimationFrame, jadi dipakai timer.
(() => {
  if (window.__mwBackground) return;
  window.__mwBackground = true;
  const raf = window.requestAnimationFrame.bind(window);
  const cancel = window.cancelAnimationFrame.bind(window);
  const timers = new Map();
  let next = -1;
  window.requestAnimationFrame = (cb) => {
    if (document.visibilityState !== 'hidden') return raf(cb);
    const id = next--;
    timers.set(id, setTimeout(() => { timers.delete(id); cb(performance.now()); }, 32));
    return id;
  };
  window.cancelAnimationFrame = (id) => {
    if (!timers.has(id)) return cancel(id);
    clearTimeout(timers.get(id));
    timers.delete(id);
  };
})();
