/* SpaceMouse add-on for 3D pages. One file, no dependencies, shared by SpaceMouse Control, the QLX viewer and KGO 3D.
   SpaceMouse Control (the small Windows program) reads the puck and keeps the settings; this file connects to it on
   this PC, applies the settings for one target and moves a three.js camera that has OrbitControls.

     const sm = SpaceMouse.connect({ target: 'qlx', title: document.title, onState });
     SpaceMouse.driveCamera(sm, { camera, controls, home });
     button.onclick = () => sm.toggle();

   Nothing is contacted until someone turns it on; that choice is remembered per browser. */
(() => {
  const VERSION = '1.0.0', HOST = '127.0.0.1:47813', BASE = `http://${HOST}`;
  const FULL = 350;                      // counts at a full push; harder pushes are held at 1
  const clamp = (v, a, b) => Math.min(b, Math.max(a, v));

  // ---- the puck, in words. Raw order: x right, y toward you, z down, then rotation about each of those. ----
  const MOTIONS = {
    slideX: ['Slide left / right', 'left', 'right'], slideY: ['Slide toward / away', 'toward you', 'away'], lift: ['Press / lift', 'down', 'up'],
    tiltY: ['Tilt back / forward', 'back', 'forward'], tiltX: ['Tilt left / right', 'left', 'right'], twist: ['Twist', 'left', 'right'],
  };
  const puck = a => { const k = v => clamp(v / FULL, -1, 1); return { slideX: k(a[0]), slideY: k(-a[1]), lift: k(-a[2]), tiltY: k(-a[3]), tiltX: k(-a[4]), twist: k(a[5]) }; };

  // ---- targets, what each can do, and the settings it starts with ----
  // An action's + direction is the second word. dir -1 reverses the puck motion that drives it.
  const ACTIONS = {
    camera: { right: ['Move left / right', 'left', 'right'], up: ['Move down / up', 'down', 'up'], in: ['Move out / in', 'out', 'in'],
      turn: ['Turn left / right', 'left', 'right'], tilt: ['Look down / up', 'down', 'up'] },
    jib: { right: ['Swing the arm left / right', 'left', 'right'], up: ['Arm down / up', 'down', 'up'], turn: ['Pan left / right', 'left', 'right'], tilt: ['Tilt down / up', 'down', 'up'] },
  };
  const BUTTONS = {
    camera: { none: 'Nothing', slow: 'Slow while held', home: 'Back to the home view', noturn: 'Lock turning (on / off)' },
    jib: { none: 'Nothing', slow: 'Slow while held', stop: 'Stop the jib' },
  };
  const act = (axis, dir = 1, speed = 1) => ({ on: true, axis, dir, speed });
  const START = {
    camera: { feel: 'object', speed: 1, deadzone: 0.08, curve: 1.6, smooth: 0.12, single: false, buttons: { left: 'slow', right: 'home' },
      map: { right: act('slideX', -1), up: act('lift', -1), in: act('slideY', -1), turn: act('twist', -1), tilt: act('tiltY', 1) } },
    jib: { speed: 1, deadzone: 0.1, curve: 2, smooth: 0.25, single: false, buttons: { left: 'slow', right: 'stop' },
      map: { right: act('slideX', 1), up: act('lift', 1), turn: act('twist', 1), tilt: act('tiltY', -1) } },
  };
  const TARGETS = { qlx: { name: 'QLX viewer', kind: 'camera' }, kgo3d: { name: 'KGO 3D', kind: 'camera' }, jib: { name: 'Jib simulator', kind: 'jib' } };
  const defaults = target => ({ ...TARGETS[target] || { name: target, kind: 'camera' }, ...JSON.parse(JSON.stringify(START[(TARGETS[target] || {}).kind || 'camera'])) });

  /** Settings from disk, checked field by field, so an old or damaged file still gives a working puck. */
  function clean(target, saved) {
    const d = defaults(target), s = saved && typeof saved === 'object' ? saved : {};
    const num = (v, lo, hi, def) => typeof v === 'number' && Number.isFinite(v) ? clamp(v, lo, hi) : def;
    d.speed = num(s.speed, 0.1, 4, d.speed); d.deadzone = num(s.deadzone, 0, 0.5, d.deadzone); d.curve = num(s.curve, 1, 3, d.curve); d.smooth = num(s.smooth, 0, 1, d.smooth);
    d.single = s.single === true;
    if (d.feel && s.feel === 'fly') { d.feel = 'fly'; for (const m of Object.values(d.map)) m.dir = -m.dir; }
    for (const [k, m] of Object.entries(d.map)) {
      const v = s.map && s.map[k]; if (!v || typeof v !== 'object') continue;
      m.on = v.on !== false; m.speed = num(v.speed, 0.05, 4, m.speed);
      if (MOTIONS[v.axis]) m.axis = v.axis;
      if (v.dir === 1 || v.dir === -1) m.dir = v.dir;
    }
    for (const b of ['left', 'right']) if (s.buttons && BUTTONS[d.kind][s.buttons[b]]) d.buttons[b] = s.buttons[b];
    return d;
  }

  /** Puck position to action rates (-1..1 times speed): one-at-a-time, centre dead zone, curve, speed, then smoothing. */
  class Mapper {
    constructor(profile) { this.lead = null; this.rate = {}; this.use(profile); }
    use(profile) { this.p = profile; for (const k of Object.keys(profile.map)) this.rate[k] = this.rate[k] || 0; }
    shape(v) { const z = this.p.deadzone, m = (Math.abs(v) - z) / (1 - z); return m <= 0 ? 0 : Math.sign(v) * m ** this.p.curve; }
    /** What the puck asks for right now, before smoothing. */
    want(motion, slow) {
      const out = {}, p = this.p;
      if (p.single) {   // keep the leading motion until another is clearly stronger, so it doesn't flicker between two
        let best = null; for (const [k, v] of Object.entries(motion)) if (!best || Math.abs(v) > Math.abs(motion[best])) best = k;
        if (Math.abs(motion[best]) <= p.deadzone) this.lead = null;
        else if (!this.lead || Math.abs(motion[best]) > 1.3 * Math.abs(motion[this.lead])) this.lead = best;
      } else this.lead = null;
      for (const [k, m] of Object.entries(p.map))
        out[k] = !m.on || (p.single && m.axis !== this.lead) ? 0 : this.shape(motion[m.axis]) * m.dir * m.speed * p.speed * (slow ? 0.25 : 1);
      return out;
    }
    step(motion, dt, slow) {
      const w = this.want(motion, slow), k = this.p.smooth > 0 ? 1 - Math.exp(-dt / this.p.smooth) : 1;
      for (const a of Object.keys(w)) { this.rate[a] += (w[a] - this.rate[a]) * k; if (!w[a] && Math.abs(this.rate[a]) < 0.002) this.rate[a] = 0; }
      return this.rate;
    }
    still() { return Object.values(this.rate).every(v => !v); }
    stop() { for (const k of Object.keys(this.rate)) this.rate[k] = 0; this.lead = null; }
  }

  // ---- the link to SpaceMouse Control ----
  /** state: 'off' | 'connecting' | 'waiting' (program not running) | 'nopuck' | 'ready' */
  function connect({ target, title = '', onState = () => {}, always = false, onMessage = () => {} }) {   // always: SpaceMouse Control's own page
    const KEY = 'spacemouse.on';
    const remembered = () => { try { return localStorage.getItem(KEY) === '1'; } catch (e) { return false; } };
    const remember = on => { try { on ? localStorage.setItem(KEY, '1') : localStorage.removeItem(KEY); } catch (e) {} };
    let ws = null, popup = null, timer = 0, wanted = false, device = '', linked = false;
    const sm = { target, state: 'off', device: '', raw: [0, 0, 0, 0, 0, 0], motion: puck([0, 0, 0, 0, 0, 0]), buttons: 0, profile: clean(target), settings: null, listeners: [],
      on(f) { sm.listeners.push(f); }, setupUrl: `${BASE}/#${encodeURIComponent(target)}` };
    const tell = what => { for (const f of sm.listeners) f(what); };
    const centre = () => { sm.raw = [0, 0, 0, 0, 0, 0]; sm.motion = puck(sm.raw); sm.buttons = 0; };
    function state(s) {
      if (s !== 'ready') { centre(); tell('motion'); }
      sm.device = device; if (sm.state === s) return; sm.state = s; onState(s, sm); tell('state');
    }
    sm.apply = settings => { sm.settings = settings; sm.profile = clean(sm.target, settings && settings[sm.target]); tell('profile'); };
    function take(m) {
      if (m.t === 'm' && Array.isArray(m.a) && m.a.length === 6 && m.a.every(Number.isFinite)) {
        if (sm.state !== 'ready') return;
        const was = sm.buttons; sm.raw = m.a; sm.motion = puck(m.a); sm.buttons = m.b | 0;
        if (sm.buttons !== was) tell({ pressed: sm.buttons & ~was, released: was & ~sm.buttons });
        tell('motion');
      } else if (m.t === 'device') { device = String(m.name || ''); centre(); state(device ? 'ready' : 'nopuck'); }
      else if (m.t === 'settings') sm.apply(m.settings);
      onMessage(m);
    }
    function open(fromClick) {
      clearTimeout(timer); if (!wanted || ws || linked) return;
      if (sm.state === 'off') state('connecting');
      let s; try { s = ws = new WebSocket(`ws://${HOST}/ws`); } catch (e) { ws = null; return missed(fromClick); }
      s.onopen = () => { s.send(`HELLO\n${target}\n${title}`); };
      s.onmessage = e => { let m; try { m = JSON.parse(e.data); } catch (x) { return; } take(m); };
      s.onclose = () => { if (ws !== s) return; ws = null; device = ''; missed(fromClick); };
    }
    // No answer: the program isn't running, or this browser keeps pages off the local network (it always does for a page
    // on plain http from another machine). A small window from the program itself can still pass the puck on.
    async function missed(fromClick) {
      if (!wanted || linked) return;
      let barred = !window.isSecureContext && location.protocol !== 'file:';
      if (!barred) try { barred = (await navigator.permissions.query({ name: 'loopback-network' })).state === 'denied'; } catch (e) {}
      if (barred && fromClick && !(popup && !popup.closed)) popup = window.open(`${BASE}/link`, 'spacemouse-link', 'popup,width=380,height=220');
      state('waiting');
      timer = setTimeout(() => open(false), 3000);
    }
    window.addEventListener('message', e => {
      if (!popup || e.source !== popup || e.origin !== BASE || !e.data || e.data.spacemouse !== 1 || !wanted) return;
      if (e.data.bye) { linked = false; device = ''; state('waiting'); timer = setTimeout(() => open(false), 3000); return; }
      if (!linked) { linked = true; clearTimeout(timer); if (ws) { const s = ws; ws = null; s.close(); } popup.postMessage({ spacemouse: 1, target, title }, BASE); }
      if (e.data.msg) take(e.data.msg);
    });
    sm.save = settings => { sm.apply(settings); if (ws && ws.readyState === 1) ws.send('SAVE\n' + JSON.stringify(settings)); };
    sm.turnOn = fromClick => { wanted = true; if (!always) remember(true); open(!!fromClick); };
    sm.turnOff = () => {
      wanted = false; remember(false); clearTimeout(timer); linked = false; device = '';
      if (ws) { const s = ws; ws = null; s.close(); } if (popup && !popup.closed) popup.close(); popup = null; state('off');
    };
    sm.toggle = () => (wanted ? sm.turnOff() : sm.turnOn(true));
    if (always || remembered()) sm.turnOn(false);
    return sm;
  }

  /** Move a camera that OrbitControls also moves. Mouse and touch keep working; the puck adds to them.
      opts: camera, controls, home() for the Home button, walk(rates) for a page with its own walk mode (return true when it
      took the input), background: true to move even when this page isn't the one in front. */
  function driveCamera(sm, { camera, controls, home = () => {}, walk = null, background = false, render = () => {} }) {
    const map = new Mapper(sm.profile);
    let raf = 0, last = 0, moving = false, noturn = false, lastMove = -1e9;
    const front = () => background || document.hasFocus();
    const REST = puck([0, 0, 0, 0, 0, 0]);
    function frame(now) {
      raf = 0;
      const dt = Math.min(0.1, Math.max(0.001, (now - last) / 1000)); last = now;
      const { left, right } = sm.profile.buttons, held = f => (left === f && sm.buttons & 1) || (right === f && sm.buttons & 2);
      const r = map.step(front() ? sm.motion : REST, dt, held('slow'));
      const v = noturn ? { ...r, turn: 0, tilt: 0 } : r, any = Object.values(v).some(x => x);
      if (any) {
        lastMove = now;
        if (!(walk && walk(v))) if (controls.enabled !== false) { if (!moving) { moving = true; controls.dispatchEvent({ type: 'start' }); } move(v, dt); }
      } else if (walk) walk(null);
      if (!map.still() || any) kick();
      else if (moving) { moving = false; controls.dispatchEvent({ type: 'end' }); }
    }
    function kick() { if (!raf) { if (!moving && map.still()) last = performance.now(); raf = requestAnimationFrame(frame); } }
    function move(v, dt) {
      const p = camera.position, t = controls.target;
      const o = [p.x - t.x, p.y - t.y, p.z - t.z]; let d = Math.hypot(...o) || 1e-6;
      let th = Math.atan2(o[0], o[2]), ph = Math.acos(clamp(o[1] / d, -1, 1));
      const fly = sm.profile.feel === 'fly', lo = controls.minDistance || 0, hi = controls.maxDistance || Infinity;
      const pace = clamp(d, Math.max(lo, 4 * (camera.near || 0.1)), hi) * 0.9 * dt;     // slower up close, faster far out
      // left/right and in/out stay level; height only changes with "up"
      const add = [Math.cos(th) * v.right * pace, v.up * pace, -Math.sin(th) * v.right * pace];
      if (fly) { add[0] -= Math.sin(th) * v.in * pace; add[2] -= Math.cos(th) * v.in * pace; }
      const th0 = th, ph0 = ph, d0 = d;
      th -= v.turn * 1.6 * dt;
      ph = clamp(ph + v.tilt * 1.2 * dt, Math.max(controls.minPolarAngle || 0, 0.02), Math.min(controls.maxPolarAngle === undefined ? Math.PI : controls.maxPolarAngle, Math.PI - 0.02));
      if (v.tilt * (ph - ph0) < 0) ph = ph0;                                             // already past a limit the page set itself
      if (!fly) d = clamp(d * Math.exp(-v.in * 1.4 * dt), Math.min(lo, d0), Math.max(hi, d0));
      const spin = th !== th0 || ph !== ph0 || d !== d0;
      const n = spin ? [d * Math.sin(ph) * Math.sin(th), d * Math.cos(ph), d * Math.sin(ph) * Math.cos(th)] : o;
      if (fly) { p.set(p.x + add[0], p.y + add[1], p.z + add[2]); t.set(p.x - n[0], p.y - n[1], p.z - n[2]); }   // turn about the camera
      else { t.set(t.x + add[0], t.y + add[1], t.z + add[2]); p.set(t.x + n[0], t.y + n[1], t.z + n[2]); }          // turn about what it looks at
      controls.update(); render();
    }
    sm.on(e => {
      if (e === 'motion') { if (front()) { if (Object.values(sm.motion).some(x => Math.abs(x) > 0.03)) lastMove = performance.now(); kick(); } }
      else if (e === 'profile') map.use(sm.profile);
      else if (e === 'state') { noturn = false; kick(); }
      else if (e.pressed && front()) for (const [bit, side] of [[1, 'left'], [2, 'right']]) if (e.pressed & bit) {
        const f = sm.profile.buttons[side]; if (f === 'home') { map.stop(); home(); } else if (f === 'noturn') noturn = !noturn;
      }
    });
    // 3Dconnexion's driver turns puck moves into wheel steps for programs it doesn't know. Drop those while the puck moves,
    // or the view would zoom twice.
    window.addEventListener('wheel', e => { if (moving || performance.now() - lastMove < 300) { e.preventDefault(); e.stopImmediatePropagation(); } }, { capture: true, passive: false });
    return { get moving() { return moving; } };
  }

  const TEXT = { off: 'Off', connecting: 'Connecting…', waiting: 'Start SpaceMouse Control on this PC', nopuck: 'Plug in the SpaceMouse', ready: 'Ready' };
  window.SpaceMouse = { VERSION, BASE, MOTIONS, ACTIONS, BUTTONS, TARGETS, TEXT, puck, defaults, clean, Mapper, connect, driveCamera };
})();
