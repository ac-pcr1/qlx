// Public demo banner. Only a demo server answers /api/demo.
(async () => {
  const r = await fetch('/api/demo').then(x => x.ok ? x.json() : null).catch(() => null);
  if (!r?.demo) return;
  const bar = document.createElement('div');
  bar.style.cssText = 'position:fixed;right:12px;bottom:84px;z-index:9999;background:#ffb000;color:#07090b;font:600 12px system-ui;padding:6px 10px;border-radius:4px;display:flex;gap:10px;align-items:center;white-space:nowrap';
  const reset = document.createElement('button');
  reset.textContent = 'RESET';
  reset.style.cssText = 'font:600 12px system-ui;color:#fff;background:#07090b;border:0;border-radius:3px;padding:4px 10px;cursor:pointer';
  reset.onclick = async () => {
    reset.disabled = true;
    await fetch('/api/demo/reset', { method: 'POST' });
    setTimeout(() => location.reload(), 2500);
  };
  bar.append('DEMO \u00b7 NO REAL OUTPUT \u00b7 SHARED WITH OTHER VISITORS', reset);
  document.documentElement.append(bar); // the panel redraws body
})();
