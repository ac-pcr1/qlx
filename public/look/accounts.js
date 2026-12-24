// QLX web UI: accounts. Sign in with a name and password (and an authenticator code when the account has one),
// your own password and authenticator, and for an Admin the account list and access policy.
//   USER > PREFERENCES  : YOUR ACCOUNT panel (no PIN)         -> Q.account.mine()
//   SYSTEM > SETUP      : ACCOUNTS + ACCESS POLICY (Admin)    -> Q.account.admin()
// One session key serves the Setup PIN and accounts: it is sent as x-qlx-setup, the server says what it may do.
(() => {
  const Q = window.QLX, { h } = Q;
  const U = s => String(s ?? '').toUpperCase();
  const ROLES = ['view', 'operator', 'programmer', 'engineer', 'admin'];
  const ROLE_NOTE = { view: 'LOOK ONLY', operator: 'FIRE LOOKS', programmer: '+ EDIT LOOKS, GROUPS, PALETTES, SUBS', engineer: '+ SETUP: PATCH, OUTPUTS, TRIGGERS', admin: '+ ACCOUNTS' };
  let redraw = () => {};
  let users = null, shown = null;
  const A = Q.account = { redrawWith: fn => { redraw = fn; } };

  A.refresh = async () => {
    const who = await Q.call('GET', '/api/auth/whoami');
    if (who.offline) return; // no answer is not a sign-out
    Q.auth = who;
    Q.setupOk = !!Q.auth.setup;
    if (Q.setupKey && !Q.auth.setup && !Q.auth.user) Q.dropKey();
  };
  // after a sign-in: keep the key, learn what it may do, draw again
  A.signedIn = async key => {
    Q.keepKey(key);
    await A.refresh();
    users = null;
    Q.render(true); redraw(true);
  };
  A.signIn = async (user, password, code) => {
    const r = await Q.call('POST', '/api/auth/login', { user, password, code: code || undefined });
    Q.feedback(`SIGN IN · ${r.ok ? U(user) : 'REFUSED'}`, !r.ok);
    if (r.ok) await A.signedIn(r.key);
    return r;
  };
  A.signOut = async () => {
    await Q.call('POST', '/api/auth/logout', {});
    Q.dropKey(); await A.refresh(); users = null; Q.render(true); redraw(true);
  };
  const say = (r, ok) => Q.toast(r.message || (r.ok ? ok : 'NOT DONE'), !r.ok);
  const field = (label, attrs = {}) => h('label', { class: 'dim m', style: { display: 'grid', gap: '2px', fontSize: '11px' } }, label, h('input', { class: 'm', autocomplete: 'off', ...attrs }));
  const kv = rows => h('div', { class: 'kv' }, ...rows.flatMap(([k, v]) => [h('span', {}, k), h('b', {}, String(v))]));

  // ---- YOUR ACCOUNT ----
  function mine() {
    const w = Q.auth || {};
    const yours = w.user;
    const head = h('div', { class: 'hd' }, 'YOUR ACCOUNT', h('span', { class: 'r dim m' }, w.accounts ? 'THIS BROWSER' : 'NO ACCOUNTS YET'));
    const status = kv([['ROLE', U(w.role)], ['SIGNED IN', yours ? U(yours) : (Q.setupOk ? 'SETUP PIN' : 'NO')], ['NETWORK', w.trusted ? 'CONTROL ROOM' : 'REMOTE']]);
    if (!yours) {
      const n = field('NAME', { name: 'user' }), p = field('PASSWORD', { type: 'password', autocomplete: 'current-password' }), c = field('AUTHENTICATOR CODE', { inputmode: 'numeric', maxlength: 12, style: { display: 'none' } });
      const go = async () => {
        const r = await A.signIn(n.querySelector('input').value.trim(), p.querySelector('input').value, c.querySelector('input').value);
        if (r.needCode) { c.style.display = 'grid'; c.querySelector('input').focus(); } else if (!r.ok) Q.toast(r.message, true);
      };
      for (const i of [n, p, c]) i.addEventListener('keydown', e => { if (e.key === 'Enter') go(); });
      return h('div', { class: 'panel setpanel' }, head, status,
        w.accounts ? h('div', { class: 'row', style: { gap: '10px', alignItems: 'end', flexWrap: 'wrap' } }, n, p, c, h('button', { class: 'on', onclick: go }, 'SIGN IN'))
          : h('p', { class: 'dim m' }, 'NO ACCOUNTS: EVERYONE RUNS AND EDITS, SETUP NEEDS THE PIN. AN ADMIN ADDS ACCOUNTS IN SYSTEM > SETUP.'));
    }
    return h('div', { class: 'panel setpanel' }, head, status,
      h('div', { class: 'row', style: { marginTop: '10px' } },
        h('button', { onclick: A.signOut }, 'SIGN OUT'),
        h('button', { onclick: changePassword }, 'PASSWORD…'),
        h('button', { onclick: setupAuthenticator }, 'AUTHENTICATOR…')),
      shown ? h('div', { class: 'warn m', style: { marginTop: '10px', whiteSpace: 'pre-wrap' } }, shown) : null);
  }
  async function changePassword() {
    const old = await Q.prompt('CURRENT PASSWORD:'); if (old == null) return;
    const nw = await Q.prompt('NEW PASSWORD (6 OR MORE CHARACTERS):'); if (nw == null) return;
    say(await Q.call('POST', '/api/auth/password', { old, new: nw }), 'PASSWORD CHANGED');
  }
  async function setupAuthenticator() {
    const b = await Q.call('POST', '/api/auth/totp/begin', {});
    if (!b.ok) return say(b);
    shown = `ADD TO YOUR AUTHENTICATOR APP (TIME-BASED, 6 DIGITS):\nKEY  ${b.secret.match(/.{1,4}/g).join(' ')}\n${b.uri}`;
    redraw(true);
    const code = await Q.prompt('TYPE THE 6-DIGIT CODE THE APP SHOWS:');
    if (code == null) { shown = null; redraw(true); return; }
    const c = await Q.call('POST', '/api/auth/totp/confirm', { code });
    if (!c.ok) { say(c); return; }
    shown = `AUTHENTICATOR ON. RECOVERY CODES (EACH WORKS ONCE, SHOWN NOW ONLY):\n${c.recovery.join('   ')}`;
    await A.refresh(); redraw(true);
  }

  // ---- ACCOUNTS (Admin) ----
  async function load() { users = await Q.call('GET', '/api/auth/users'); redraw(true); }
  A.loadUsers = load;
  function admin() {
    if (Q.auth?.role !== 'admin') return null;
    if (!users) { load(); return h('div', { class: 'panel setpanel' }, h('div', { class: 'hd' }, 'ACCOUNTS'), h('div', { class: 'dim m' }, 'LOADING')); }
    if (!users.ok) return h('div', { class: 'panel setpanel' }, h('div', { class: 'hd' }, 'ACCOUNTS'), h('div', { class: 'warn m' }, U(users.message)));
    const act = async (path, body, okMsg) => { const r = await Q.call('POST', path, body); say(r, okMsg); await load(); };
    const row = u => h('tr', {},
      h('td', {}, h('b', {}, U(u.name)), u.disabled ? h('span', { class: 'tag dim' }, ' DISABLED') : null),
      h('td', {}, h('select', { 'aria-label': `Role of ${u.name}`, onchange: e => act('/api/auth/user/set', { name: u.name, role: e.target.value }, 'SAVED') },
        ROLES.map(r => h('option', { value: r, selected: r === u.role, title: ROLE_NOTE[r] }, U(r))))),
      h('td', { class: 'dim m' }, u.totp ? `AUTHENTICATOR · ${u.recovery} CODES` : '—'),
      h('td', { class: 'acts' },
        h('button', { onclick: () => act('/api/auth/user/set', { name: u.name, disabled: !u.disabled }, 'SAVED') }, u.disabled ? 'ENABLE' : 'DISABLE'),
        h('button', { onclick: async () => { const p = await Q.prompt(`TEMPORARY PASSWORD FOR ${U(u.name)} (6 OR MORE):`); if (p != null) act('/api/auth/user/set', { name: u.name, password: p }, 'PASSWORD SET'); } }, 'PASSWORD…'),
        u.totp ? h('button', { onclick: async () => { if (await Q.confirm(`TURN OFF THE AUTHENTICATOR FOR ${U(u.name)}?`, 'TURN OFF', true)) act('/api/auth/user/set', { name: u.name, totpOff: true }, 'AUTHENTICATOR OFF'); } }, 'RESET 2FA') : null,
        h('button', { class: 'danger', onclick: async () => { if (await Q.confirm(`DELETE ${U(u.name)}?`, 'DELETE', true)) act('/api/auth/user/delete', { name: u.name }, 'DELETED'); } }, 'DELETE')));
    const n = field('NAME'), p = field('PASSWORD', { type: 'password' });
    const r = h('select', { 'aria-label': 'Role' }, ROLES.map(x => h('option', { value: x, selected: x === 'operator' }, U(x))));
    const add = () => act('/api/auth/user', { name: n.querySelector('input').value.trim(), password: p.querySelector('input').value, role: r.value }, 'ADDED');
    const pol = users.policy || {};
    const polSave = (k, v) => act('/api/auth/policy', { [k]: v }, 'SAVED');
    const sel = (label, key, opts, cur) => h('label', { class: 'dim m', style: { display: 'grid', gap: '2px', fontSize: '11px' } }, label,
      h('select', { onchange: e => polSave(key, e.target.value) }, opts.map(([v, l]) => h('option', { value: v, selected: v === cur }, l))));
    const nets = field('TRUSTED NETWORKS (CONTROL ROOM), COMMA SEPARATED', { value: (pol.trusted || []).join(', '), placeholder: 'EMPTY: EVERY ADDRESS' });
    nets.querySelector('input').addEventListener('change', e => polSave('trusted', e.target.value.split(',').map(s => s.trim()).filter(Boolean)));
    return h('div', { class: 'panel setpanel wide' },
      h('div', { class: 'hd' }, 'ACCOUNTS', h('span', { class: 'r dim m' }, 'THIS CONTROLLER · <SHOW>.ACCESS.JSON')),
      h('table', { class: 't' }, h('tr', {}, ['NAME', 'ROLE', 'AUTHENTICATOR', ''].map(x => h('th', {}, x))), users.users.map(row)),
      h('div', { class: 'row', style: { gap: '10px', alignItems: 'end', flexWrap: 'wrap', marginTop: '10px' } }, n, p, h('label', { class: 'dim m', style: { display: 'grid', gap: '2px', fontSize: '11px' } }, 'ROLE', r), h('button', { class: 'on', onclick: add }, 'ADD ACCOUNT')),
      h('p', { class: 'dim m' }, 'ROLES: ' + ROLES.map(x => `${U(x)} ${ROLE_NOTE[x]}`).join(' · ') + '. THE SETUP PIN STAYS AS THE WAY BACK IN (CONTROL ROOM ONLY).'),
      h('div', { class: 'hd', style: { marginTop: '12px' } }, 'ACCESS POLICY'),
      h('div', { class: 'row', style: { gap: '10px', alignItems: 'end', flexWrap: 'wrap' } },
        sel('NO LOGIN, CONTROL ROOM GETS', 'anonymous', [['view', 'VIEW'], ['operator', 'OPERATOR'], ['programmer', 'PROGRAMMER']], pol.anonymous || 'operator'),
        sel('AUTHENTICATOR CODE', 'totp', [['off', 'NEVER'], ['remote', 'OFF THE CONTROL ROOM'], ['all', 'ALWAYS']], pol.totp || 'remote'),
        nets),
      h('p', { class: 'dim m' }, 'NO LOGIN OFF THE TRUSTED NETWORKS IS VIEW ONLY. THIS IS PER CONTROLLER: DO THE SAME ON THE PAIR\'S OTHER COPY.'));
  }
  A.mine = mine; A.admin = admin;
})();
