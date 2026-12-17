// Deteksi ringan status halaman Muse (tidak mengklik tombol apa pun).
(() => {
  const loginPane = document.querySelector('[data-testid="native-auth-access-pane"], input[type="password"]');
  if (loginPane) {
    return JSON.stringify({ loggedIn: false, working: false, needsApproval: false });
  }
  const stopBtn = document.querySelector(
    'button[aria-label*="Stop" i], button[aria-label*="Hentikan" i], button[data-testid*="stop" i]'
  );
  const approveCard = [...document.querySelectorAll('[role="dialog"], [data-testid*="permission" i], [data-testid*="approve" i]')]
    .some((el) => el.getBoundingClientRect().width > 0);
  return JSON.stringify({
    loggedIn: true,
    working: Boolean(stopBtn),
    needsApproval: approveCard,
  });
})();
