/* KIOSK: the app window full screen with no frame, and back. Corner button (always visible, no hover), Ctrl+Alt+K,
   and F11 in the desktop app. In the app the window itself goes full screen (shell commands kiosk_state, set_kiosk;
   QLX.exe --kiosk starts that way); in a browser it is the browser's full screen (needs a click). While on, the
   corner button reads EXIT KIOSK and is large. Not on phones. */
(() => {
  if (window.QLXKiosk) return;
  const T = window.__TAURI_INTERNALS__;
  const native = !!(T && T.invoke);
  let on = false;
  let btn = null;
  const phone = () => !!(window.Q && window.Q.phone) || matchMedia('(max-width: 700px)').matches;

  const read = async () => {
    if (native) { try { return !!(await T.invoke('kiosk_state')); } catch { return on; } }
    return !!document.fullscreenElement;
  };
  const paint = () => {
    if (!btn) return;
    btn.hidden = phone();
    btn.classList.toggle('on', on);
    btn.textContent = on ? 'EXIT KIOSK' : 'KIOSK';
    btn.title = (on ? 'Exit kiosk' : 'Kiosk') + ' (Ctrl+Alt+K' + (native ? ', F11' : '') + ')';
    btn.setAttribute('aria-pressed', on ? 'true' : 'false');
    document.documentElement.classList.toggle('kiosk', on);
  };
  const set = async want => {
    want = !!want;
    try {
      if (native) await T.invoke('set_kiosk', { on: want });
      else if (want) await document.documentElement.requestFullscreen();
      else if (document.fullscreenElement) await document.exitFullscreen();
    } catch (e) { window.Q?.toast?.('KIOSK REFUSED', true); }
    on = await read();
    paint();
    return on;
  };
  const toggle = () => set(!on);

  const start = async () => {
    btn = document.createElement('button');
    btn.id = 'kioskbtn';
    btn.type = 'button';
    btn.addEventListener('click', toggle);
    document.documentElement.appendChild(btn);
    on = await read();
    paint();
    addEventListener('resize', async () => { const v = await read(); if (v !== on) { on = v; } paint(); });
    document.addEventListener('fullscreenchange', async () => { on = await read(); paint(); });
  };
  // Capture phase, ahead of the command line's typing rule.
  addEventListener('keydown', e => {
    const k = e.ctrlKey && e.altKey && !e.metaKey && e.code === 'KeyK';
    const f11 = native && e.key === 'F11' && !e.ctrlKey && !e.altKey && !e.metaKey;
    if (!k && !f11) return;
    if (phone()) return;
    e.preventDefault(); e.stopImmediatePropagation();
    toggle();
  }, true);

  window.QLXKiosk = { set, toggle, get on() { return on; } };
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', start); else start();
})();
