// File operations, one set of verbs (Q.files). SAVE writes where the show is saved; every copy that leaves
// this machine's data (SAVE AS > THIS COMPUTER, EXPORT, log/report exports) goes through Q.files.save:
//   DESKTOP APP   native save dialog (shell command save_file); the app writes the file; result = full path.
//   BROWSER       file dialog where the browser has one (the browser gives a name, never a path);
//                 else the browser's download: where it lands is the browser's setting, not known here.
// Result line (Q.feedback): <WHAT> · SAVED <full path> | SAVED <name> (BROWSER: NO PATH) | DOWNLOAD STARTED <name> | CANCELLED | NOT SAVED <why>.
// Command line (same actions as the buttons): SAVE, SAVE AS, EXPORT, OPEN SHOW, IMPORT, RESTORE … FROM (part.js).
(() => {
  const Q = window.QLX;
  const U = s => String(s ?? '').toUpperCase();
  const shell = () => (window.__TAURI_INTERNALS__?.invoke ? window.__TAURI_INTERNALS__.invoke : null);
  const filename = (res, fallback) => /filename="?([^";]+)"?/i.exec(res.headers.get('content-disposition') || '')?.[1] || fallback;

  // The text to write: given, or fetched from a server URL (an attachment: its name comes from the server).
  async function bodyOf({ url, text, name }) {
    if (text != null) return { text: String(text), name };
    const res = await fetch(url, { headers: Q.setupKey ? { 'x-qlx-setup': Q.setupKey } : {} });
    const t = await res.text();
    const nm = filename(res, name);
    if (!res.ok || !nm) {
      let msg = `HTTP ${res.status}`; try { msg = JSON.parse(t).message || msg; } catch { /* not JSON */ }
      throw new Error(msg);
    }
    return { text: t, name: nm };
  }

  // Q.files.save({ what, name, url | text, type }) -> { ok, via, path?, cancelled? }
  async function save({ what = 'EXPORT', name = 'file.txt', url, text, type = 'application/json', forceDownload = false, copied = false }) {
    const label = U(what);
    // A copy of the show: the station remembers where it went (SHOW FILE > COPY).
    const note = async (place, path) => {
      if (!copied) return;
      const r = await Q.call('POST', '/api/show/copied', { where: place, path }).catch(() => null);
      if (r?.saved && Q.state) Q.state.saved = { ...(Q.state.saved || {}), copy: r.saved.copy };
    };
    let body;
    try { body = await bodyOf({ url, text, name }); }
    catch (e) { Q.feedback(`${label} · NOT SAVED · ${U(e.message).slice(0, 60)}`, true); Q.toast(`${label} · ${U(e.message)}`, true); return { ok: false }; }
    const file = body.name;
    // 1. Desktop app: native dialog, written by the shell.
    const invoke = forceDownload ? null : shell();
    if (invoke) {
      try {
        const path = await invoke('save_file', { name: file, body: body.text });
        if (path == null) { Q.feedback(`${label} · CANCELLED · NOTHING WRITTEN`); return { ok: false, cancelled: true, via: 'dialog' }; }
        Q.feedback(`${label} · SAVED ${path}`); Q.toast(`SAVED ${path}`);
        await note('THIS COMPUTER', path);
        return { ok: true, via: 'app', path };
      } catch (e) {
        const why = String(e?.message || e);
        // A panel on another server may not call the shell: fall through to the browser ways.
        if (!/not allowed|not found|unknown command/i.test(why)) { Q.feedback(`${label} · NOT SAVED · ${U(why).slice(0, 80)}`, true); Q.toast(`NOT SAVED: ${U(why)}`, true); return { ok: false }; }
      }
    }
    // 2. Browser file dialog.
    if (!forceDownload && typeof window.showSaveFilePicker === 'function') {
      let handle;
      try { handle = await window.showSaveFilePicker({ suggestedName: file, types: [{ description: file.split('.').pop().toUpperCase(), accept: { [type.split(';')[0]]: [`.${file.split('.').pop()}`] } }] }); }
      catch (e) {
        if (e?.name === 'AbortError') { Q.feedback(`${label} · CANCELLED · NOTHING WRITTEN`); return { ok: false, cancelled: true, via: 'dialog' }; }
        handle = null; // blocked here (frame, policy): download instead
      }
      if (handle) {
        try { const w = await handle.createWritable(); await w.write(body.text); await w.close(); }
        catch (e) { Q.feedback(`${label} · NOT SAVED · ${U(e.message).slice(0, 60)}`, true); Q.toast(`NOT SAVED: ${U(e.message)}`, true); return { ok: false }; }
        Q.feedback(`${label} · SAVED ${handle.name} · BROWSER GIVES NO PATH`); Q.toast(`SAVED ${handle.name}`);
        await note('THIS COMPUTER', handle.name);
        return { ok: true, via: 'browser', path: handle.name };
      }
    }
    // 3. Download.
    const u = URL.createObjectURL(new Blob([body.text], { type }));
    const a = Object.assign(document.createElement('a'), { href: u, download: file });
    document.body.append(a); a.click(); a.remove(); setTimeout(() => URL.revokeObjectURL(u), 5000);
    Q.feedback(`${label} · DOWNLOAD STARTED · ${file} · IN THE BROWSER'S DOWNLOAD FOLDER`); Q.toast(`DOWNLOAD STARTED: ${file}`);
    await note('BROWSER DOWNLOAD', file);
    return { ok: true, via: 'download', path: null };
  }

  // Whether SAVE can show a dialog here (the SAVE AS dialog words depend on it).
  const dialog = () => (shell() ? 'app' : typeof window.showSaveFilePicker === 'function' ? 'browser' : null);

  // Command line: the same actions as the buttons. Returns a result like /api/cmd, or null when the line is not one.
  const click = async sel => { for (let i = 0; i < 20 && !document.querySelector(sel); i++) await new Promise(r => setTimeout(r, 50)); const b = document.querySelector(sel); if (b) b.click(); return !!b; };
  async function line(text) {
    // RESTORE … FROM, APPLY, CANCEL: part.js (restore by part)
    const part = await Q.part?.line(text);
    if (part) return part;
    const w = String(text || '').trim().toUpperCase().replace(/\s+/g, ' ');
    if (w === 'SAVE') { await Q.saveShow(); return { ok: true, echo: 'SAVE' }; }
    if (w === 'SAVE AS') { Q.saveShowAs(); return { ok: true, echo: 'SAVE AS' }; }
    const page = { 'EXPORT': 'export', 'OPEN SHOW': 'open', 'IMPORT': 'import' }[w];
    if (!page) return null;
    if (Q.page !== 'show') await Q.go('show');
    const ok = await click(`[data-fileop="${page}"]`);
    return ok ? { ok: true, echo: w } : { ok: false, echo: w, message: 'SETUP PIN NEEDED' };
  }
  Q.files = { save, dialog, line };
})();
