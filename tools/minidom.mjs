// Just enough of a browser to run the panel's own scripts (public/look) in Node against a live engine, for
// tools/panel-live.mjs: elements, selectors, events, focus, dialogs. No layout and no CSS: sizes read 0, so nothing
// about looks can be tested here (tools/panel-smoke.mjs does that in a real browser). It follows the browser where the
// tests depend on it: an element taken out of the page loses focus, gets no click, no drag and no dialog close event.
import { registerHooks } from 'node:module';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

const VOID_ATTRS = ['disabled', 'hidden', 'readonly', 'open', 'multiple'];
const camel = s => s.replace(/-([a-z])/g, (_, c) => c.toUpperCase()), dash = s => s.replace(/[A-Z]/g, c => `-${c.toLowerCase()}`);

// ---- selectors: tag #id .class [a] [a=v] [a^=v] [a*=v] [a$=v] :not() :checked :focus :disabled, with "a b", "a > b", lists ----
const parsed = new Map();
function parseSelector(text) {
  if (parsed.has(text)) return parsed.get(text);
  let i = 0;
  const ident = () => { let s = ''; while (i < text.length && /[\w-]|\\|[^\x00-\x7f]/.test(text[i])) { if (text[i] === '\\') i++; s += text[i++]; } return s; };
  const compound = () => {
    const tests = [];
    for (;;) {
      const c = text[i];
      if (c === '*') { i++; tests.push(() => true); }
      else if (c === '#') { i++; const v = ident(); tests.push(e => e.id === v); }
      else if (c === '.') { i++; const v = ident(); tests.push(e => e.classList.contains(v)); }
      else if (c === '[') {
        const end = i + /^\[(?:"[^"]*"|'[^']*'|[^\]])*/.exec(text.slice(i))[0].length, m = /^\[\s*([\w-]+)\s*(?:([\^*$~]?=)\s*(?:"([^"]*)"|'([^']*)'|([^\]\s]*)))?\s*$/.exec(text.slice(i, end));
        if (!m) throw new Error(`selector ${text}`);
        const [, a, op] = m, v = (m[3] ?? m[4] ?? m[5] ?? '').replace(/\\(.)/g, '$1');
        i = end + 1;
        tests.push(e => { const x = e.getAttribute(a); return x != null && (!op || (op === '=' ? x === v : op === '^=' ? x.startsWith(v) : op === '*=' ? x.includes(v) : op === '$=' ? x.endsWith(v) : x.split(/\s+/).includes(v))); });
      } else if (c === ':') {
        i++; const n = ident();
        if (n === 'not') { let depth = 1, j = ++i; while (depth) { if (text[j] === '(') depth++; if (text[j] === ')') depth--; j++; } const inner = text.slice(i, j - 1); i = j; tests.push(e => !e.matches(inner)); }
        else if (n === 'checked') tests.push(e => !!e.checked);
        else if (n === 'focus') tests.push(e => document.activeElement === e);
        else if (n === 'disabled') tests.push(e => !!e.disabled);
        else throw new Error(`selector ${text}`);
      } else if (c && /[a-zA-Z]/.test(c)) { const v = ident().toUpperCase(); tests.push(e => e.tagName === v); }
      else return tests;
    }
  };
  const list = [];
  let chain = [];
  for (;;) {
    const t = compound(); if (!t.length) throw new Error(`selector ${text}`);
    chain.push(t);
    const m = /^\s*([>,])?\s*/.exec(text.slice(i)); i += m[0].length;
    if (i >= text.length || m[1] === ',') { list.push(chain); chain = []; if (i >= text.length) break; } else chain.push(m[1] || ' ');
  }
  parsed.set(text, list);
  return list;
}
const hit = (el, chain, at = chain.length - 1) => {
  if (!chain[at].every(t => t(el))) return false;
  if (at === 0) return true;
  if (chain[at - 1] === '>') return !!el.parentElement && hit(el.parentElement, chain, at - 2);
  for (let p = el.parentElement; p; p = p.parentElement) if (hit(p, chain, at - 2)) return true;
  return false;
};

class Target {
  #on = [];
  addEventListener(type, fn, opt) {
    const capture = !!(opt === true || opt?.capture);
    if (fn && !this.#on.some(l => l.type === type && l.fn === fn && l.capture === capture)) this.#on.push({ type, fn, capture, once: !!opt?.once });
  }
  removeEventListener(type, fn, opt) { const capture = !!(opt === true || opt?.capture); this.#on = this.#on.filter(l => !(l.type === type && l.fn === fn && l.capture === capture)); }
  _run(e, phase) {
    e._cur = this;
    const call = fn => { try { fn.handleEvent ? fn.handleEvent(e) : fn.call(this, e); } catch (err) { minidom.errors.push(err); } };
    for (const l of [...this.#on]) if (l.type === e.type && (phase === 'target' || l.capture === (phase === 'capture'))) { if (e._now) break; if (l.once) this.removeEventListener(l.type, l.fn, l.capture); call(l.fn); }
    if (phase !== 'capture' && !e._now && typeof this[`on${e.type}`] === 'function') call(this[`on${e.type}`]);
  }
  dispatchEvent(e) {
    if (!(e instanceof Ev)) e = new Ev(e.type, { bubbles: e.bubbles, cancelable: e.cancelable });   // Node's own Event
    e._target = this;
    const path = []; for (let n = this.parentNode; n; n = n.parentNode) path.push(n);
    if (path.at(-1) === document && this !== window) path.push(window); else if (this === document) path.push(window);
    for (const n of [...path].reverse()) { if (e._stop) break; n._run(e, 'capture'); }
    if (!e._stop) this._run(e, 'target');
    if (e.bubbles) for (const n of path) { if (e._stop) break; n._run(e, 'bubble'); }
    return !e.defaultPrevented;
  }
}
class Ev {
  constructor(type, init = {}) { Object.assign(this, { bubbles: false, cancelable: false }, init); this.type = type; this.defaultPrevented = false; }
  get target() { return this._target; } get currentTarget() { return this._cur; }
  preventDefault() { this.defaultPrevented = true; } stopPropagation() { this._stop = true; } stopImmediatePropagation() { this._stop = this._now = true; }
}
const moved = [];           // mutation records for observers
class Node extends Target {
  parentNode = null; childNodes = [];
  get parentElement() { return this.parentNode?.nodeType === 1 ? this.parentNode : null; }
  get isConnected() { let n = this; while (n.parentNode) n = n.parentNode; return n === document; }
  get firstChild() { return this.childNodes[0] || null; } get lastChild() { return this.childNodes.at(-1) || null; }
  get children() { return this.childNodes.filter(n => n.nodeType === 1); } get childElementCount() { return this.children.length; }
  get firstElementChild() { return this.children[0] || null; } get lastElementChild() { return this.children.at(-1) || null; }
  _sib(d, only) { const k = only ? this.parentNode?.children : this.parentNode?.childNodes; return k?.[k.indexOf(this) + d] || null; }
  get nextSibling() { return this._sib(1); } get previousSibling() { return this._sib(-1); }
  get nextElementSibling() { return this._sib(1, true); } get previousElementSibling() { return this._sib(-1, true); }
  contains(n) { for (; n; n = n.parentNode) if (n === this) return true; return false; }
  remove() {
    const p = this.parentNode; if (!p) return;
    p.childNodes.splice(p.childNodes.indexOf(this), 1); this.parentNode = null;
    if (document._active && this.contains(document._active)) document._active = null;   // no blur event, as in Chrome's fix-up
  }
  removeChild(n) { n.remove(); return n; }
  insertBefore(n, ref) { n.remove(); this.childNodes.splice(ref ? this.childNodes.indexOf(ref) : this.childNodes.length, 0, n); n.parentNode = this; note(n); return n; }
  appendChild(n) { return this.insertBefore(n, null); }
  _nodes(list) { return list.map(n => (n?.nodeType ? n : new Text(n))); }
  append(...l) { for (const n of this._nodes(l)) this.insertBefore(n, null); }
  prepend(...l) { const ref = this.firstChild; for (const n of this._nodes(l)) this.insertBefore(n, ref); }
  before(...l) { for (const n of this._nodes(l)) this.parentNode.insertBefore(n, this); }
  after(...l) { const ref = this.nextSibling; for (const n of this._nodes(l)) this.parentNode.insertBefore(n, ref); }
  replaceWith(...l) { if (!this.parentNode) return; this.before(...l); this.remove(); }
  replaceChildren(...l) { for (const n of [...this.childNodes]) n.remove(); this.append(...l); }
  get textContent() { return this.childNodes.map(n => n.textContent).join(''); }
  set textContent(v) { this.replaceChildren(...(v === '' || v == null ? [] : [String(v)])); }
  querySelectorAll(sel) {
    const list = parseSelector(sel), out = [];
    const walk = n => { for (const c of n.childNodes) if (c.nodeType === 1) { if (list.some(ch => hit(c, ch))) out.push(c); walk(c); } };
    walk(this); return out;
  }
  querySelector(sel) { return this.querySelectorAll(sel)[0] || null; }
}
class Text extends Node { nodeType = 3; constructor(t) { super(); this.data = String(t); } get textContent() { return this.data; } set textContent(v) { this.data = String(v); } }
class Element extends Node {
  nodeType = 1; attrs = new Map(); #value; #checked;
  constructor(tag) {
    super(); this.tagName = String(tag).toUpperCase();
    const self = this;
    this.style = new Proxy({ setProperty(k, v) { this[k] = String(v); }, getPropertyValue(k) { return this[k] ?? ''; }, removeProperty(k) { delete this[k]; } }, {});
    this.dataset = new Proxy({}, { get: (_, k) => (typeof k === 'string' ? self.getAttribute(`data-${dash(k)}`) ?? undefined : undefined), has: (_, k) => self.hasAttribute(`data-${dash(k)}`),
      set: (_, k, v) => { self.setAttribute(`data-${dash(k)}`, v); return true; }, deleteProperty: (_, k) => { self.removeAttribute(`data-${dash(k)}`); return true; } });
    const names = () => (self.getAttribute('class') || '').split(/\s+/).filter(Boolean), put = l => self.setAttribute('class', l.join(' '));
    this.classList = { contains: c => names().includes(c), add: (...c) => put([...new Set([...names(), ...c])]), remove: (...c) => put(names().filter(x => !c.includes(x))),
      toggle: (c, on = !names().includes(c)) => { put(on ? [...new Set([...names(), c])] : names().filter(x => x !== c)); return on; } };
  }
  getAttribute(k) { return this.attrs.has(k) ? this.attrs.get(k) : null; } hasAttribute(k) { return this.attrs.has(k); }
  setAttribute(k, v) { this.attrs.set(k, String(v)); } removeAttribute(k) { this.attrs.delete(k); }
  toggleAttribute(k, on = !this.hasAttribute(k)) { on ? this.setAttribute(k, '') : this.removeAttribute(k); return on; }
  matches(s) { return parseSelector(s).some(c => hit(this, c)); }
  closest(s) { for (let n = this; n?.nodeType === 1; n = n.parentNode) if (n.matches(s)) return n; return null; }
  get innerText() { return this.hidden ? '' : this.childNodes.map(n => (n.nodeType === 3 ? n.data : n.innerText)).join(' ').replace(/\s+/g, ' ').trim(); }
  set innerHTML(v) { minidom.html.push(String(v)); this.replaceChildren(); }
  get className() { return this.getAttribute('class') || ''; } set className(v) { this.setAttribute('class', v); }
  // form values
  get options() { return this.querySelectorAll('option'); }
  get value() {
    if (this.tagName === 'OPTION') return this.getAttribute('value') ?? this.textContent;
    if (this.tagName === 'SELECT') { const o = this.options; return (o.find(x => x._sel) || o.filter(x => x.hasAttribute('selected')).at(-1) || o[0])?.value ?? ''; }
    return this.#value ?? this.getAttribute('value') ?? (this.tagName === 'TEXTAREA' ? this.textContent : '');
  }
  set value(v) {
    if (this.tagName === 'SELECT') { for (const o of this.options) { o._sel = o.value === String(v); if (!o._sel) o.removeAttribute('selected'); } return; }
    v = v == null ? '' : String(v);
    if (this.tagName === 'OPTION') { this.setAttribute('value', v); return; }
    if (this.type === 'range' && v !== '') { const lo = +(this.getAttribute('min') ?? 0), hi = +(this.getAttribute('max') ?? 100); v = String(Math.min(hi, Math.max(lo, +v))); }
    this.#value = v;
  }
  get valueAsNumber() { return this.value === '' ? NaN : Number(this.value); }
  get checked() { return this.#checked ?? this.hasAttribute('checked'); } set checked(v) { this.#checked = !!v; }
  get selected() { return this._sel ?? this.hasAttribute('selected'); } set selected(v) { if (v) { for (const o of this.closest('select')?.options || []) { o._sel = false; o.removeAttribute('selected'); } } this._sel = !!v; }
  getBoundingClientRect() { return { left: 0, top: 0, right: 0, bottom: 0, width: 0, height: 0, x: 0, y: 0 }; }
  get offsetWidth() { return 0; } get offsetHeight() { return 0; } get clientWidth() { return 0; } get clientHeight() { return 0; } get scrollWidth() { return 0; } get scrollHeight() { return 0; }
  setSelectionRange() {} select() {} scrollIntoView() {} setPointerCapture() {} releasePointerCapture() {}
  _focusable() { return this.isConnected && !this.disabled && (/^(INPUT|SELECT|TEXTAREA|BUTTON)$/.test(this.tagName) || this.hasAttribute('tabindex') || (this.tagName === 'A' && this.hasAttribute('href'))); }
  focus() {
    if (document._active === this || !this._focusable()) return;
    document._active?.blur(); document._active = this;
    this.dispatchEvent(new Ev('focus')); this.dispatchEvent(new Ev('focusin', { bubbles: true }));
  }
  blur() { if (document._active !== this) return; document._active = null; this.dispatchEvent(new Ev('blur')); this.dispatchEvent(new Ev('focusout', { bubbles: true })); }
  click() {
    if (this.disabled) return;
    if (this.tagName === 'INPUT' && this.type === 'checkbox') this.checked = !this.checked;
    const go = this.dispatchEvent(new Ev('click', { bubbles: true, cancelable: true, detail: 1, button: 0 }));
    if (this.tagName === 'INPUT' && this.type === 'checkbox') { this.dispatchEvent(new Ev('input', { bubbles: true })); this.dispatchEvent(new Ev('change', { bubbles: true })); }
    if (go && this.tagName === 'BUTTON' && (this.type || 'submit') === 'submit') this.closest('form')?.dispatchEvent(new Ev('submit', { bubbles: true, cancelable: true }));
  }
  // dialog
  showModal() { if (!this.isConnected) throw new Error('showModal: not in the page'); this.setAttribute('open', ''); this.querySelector('input, select, textarea, button')?.focus(); }
  close(v) { if (!this.hasAttribute('open')) return; this.removeAttribute('open'); if (v !== undefined) this.returnValue = v; setTimeout(() => this.dispatchEvent(new Ev('close'))); }
  returnValue = '';
}
for (const [prop, attr] of [['id'], ['title'], ['type'], ['name'], ['href'], ['src'], ['placeholder'], ['min'], ['max'], ['step']].map(([a]) => [a, a])) {
  Object.defineProperty(Element.prototype, prop, { get() { return this.getAttribute(attr) ?? ''; }, set(v) { this.setAttribute(attr, v); }, configurable: true });
}
for (const a of VOID_ATTRS) Object.defineProperty(Element.prototype, a === 'readonly' ? 'readOnly' : a, { get() { return this.hasAttribute(a); }, set(v) { this.toggleAttribute(a, !!v); }, configurable: true });
Object.defineProperty(Element.prototype, 'tabIndex', { get() { return Number(this.getAttribute('tabindex') ?? -1); }, set(v) { this.setAttribute('tabindex', v); } });

const watchers = new Set();
function note(n) { if (!watchers.size || !n.isConnected) return; moved.push({ addedNodes: [n] }); if (moved.length === 1) queueMicrotask(() => { const l = moved.splice(0); for (const w of watchers) w(l, w); }); }

let window, document;
export const minidom = { errors: [], html: [], Ev };

// Install the globals. url: the engine; phone: a phone-size touch screen; publicDir: where /lib/... imports come from.
export function install({ url, publicDir, phone = false, width = 1500, height = 950, store = {}, session = {} }) {
  window = globalThis;
  document = new Node(); document.nodeType = 9;
  const html = new Element('html'), body = new Element('body'); document.append(html); html.append(body);
  const area = init => { const m = new Map(Object.entries(init)); return { getItem: k => (m.has(k) ? m.get(k) : null), setItem: (k, v) => m.set(k, String(v)), removeItem: k => m.delete(k) }; };
  Object.assign(document, { documentElement: html, body, readyState: 'complete', hasFocus: () => true, fullscreenElement: null, title: '',
    createElement: t => new Element(t), createElementNS: (_, t) => new Element(t), createTextNode: t => new Text(t), getElementById: id => document.querySelector(`#${id.replace(/[^\w-]/g, '\\$&')}`), elementFromPoint: () => null });
  Object.defineProperty(document, 'activeElement', { get: () => (document._active?.isConnected ? document._active : body) });
  const win = new Target();
  const loc = new URL(url);
  const def = (k, v) => Object.defineProperty(globalThis, k, { value: v, writable: true, configurable: true });
  for (const [k, v] of Object.entries({ window: globalThis, self: globalThis, document, location: { href: loc.href, host: loc.host, hostname: loc.hostname, port: loc.port, protocol: 'http:', origin: loc.origin, pathname: '/', search: '', reload() {} },
    localStorage: area(store), sessionStorage: area(session), innerWidth: phone ? 390 : width, innerHeight: phone ? 844 : height, devicePixelRatio: 1, isSecureContext: false, visualViewport: null,
    navigator: { userAgent: phone ? 'Android Mobile' : 'Node', platform: 'Node', maxTouchPoints: phone ? 5 : 0, clipboard: { writeText: async () => {} } },
    matchMedia: q => ({ matches: phone && !/standalone/.test(q), addEventListener() {} }), getComputedStyle: () => ({ getPropertyValue: () => '' }), CSS: { escape: s => String(s).replace(/[^\w-]/g, '\\$&') },
    ResizeObserver: class { observe() {} disconnect() {} }, MutationObserver: class { constructor(f) { this.f = f; } observe() { watchers.add(this.f); } disconnect() { watchers.delete(this.f); } },
    requestAnimationFrame: f => setTimeout(() => f(performance.now()), 8), cancelAnimationFrame: clearTimeout,
    KeyboardEvent: Ev, PointerEvent: Ev, MouseEvent: Ev, Element, HTMLElement: Element, Node, open: () => null, getSelection: () => null, scrollTo() {} })) def(k, v);
  for (const m of ['addEventListener', 'removeEventListener', 'dispatchEvent', '_run']) def(m, win[m].bind(win));
  win.parentNode = null;
  document.parentNode = null;
  const realFetch = globalThis.fetch;
  minidom.fetch = (u, o) => realFetch(new URL(u, url), o);
  def('fetch', (u, o) => minidom.fetch(u, o));
  registerHooks({ resolve: (s, c, next) => (s.startsWith('/lib/') ? { url: pathToFileURL(join(publicDir, s.split('?')[0])).href, shortCircuit: true } : next(s, c)) });
  process.on('unhandledRejection', e => minidom.errors.push(e));
  process.on('uncaughtException', e => minidom.errors.push(e));
}

// ---- a hand on the page ----
const ev = (type, o = {}) => new Ev(type, { bubbles: true, cancelable: true, button: 0, buttons: 1, pointerId: 1, isPrimary: true, pointerType: 'mouse', clientX: 0, clientY: 0, detail: 1, ...o });
export const sleep = ms => new Promise(r => setTimeout(r, ms));
// Press, hold (another station acts meanwhile), let go. A click lands only if the control is still the one pressed.
export async function press(el, hold = 60) {
  const modal = document.querySelectorAll('dialog[open]').at(-1);
  if (modal && !modal.contains(el)) throw new Error('covered by a dialog');
  el.dispatchEvent(ev('pointerdown'));
  const f = el.closest('input, select, textarea, button, [tabindex]'); if (f) f.focus(); else document._active?.blur();
  if (typeof hold === 'function') await hold(); else await sleep(hold);
  (el.isConnected ? el : document.body).dispatchEvent(ev('pointerup', { buttons: 0 }));
  if (el.isConnected) el.click();
  await sleep(30);
}
// Drag a slider through values; a slider taken off the page stops following the hand.
export async function drag(el, values, every = 150) {
  el.dispatchEvent(ev('pointerdown')); el.focus();
  for (const v of values) { await sleep(every); if (!el.isConnected) break; el.value = v; el.dispatchEvent(ev('input')); }
  (el.isConnected ? el : document.body).dispatchEvent(ev('pointerup', { buttons: 0 }));
  if (el.isConnected) el.dispatchEvent(ev('change'));
}
// Type on the keyboard: keys go wherever the focus is.
export async function type(text, every = 60) {
  for (const key of text) {
    if (document.activeElement.dispatchEvent(ev('keydown', { key }))) {
      const t = document.activeElement;
      if (/^(INPUT|TEXTAREA)$/.test(t.tagName)) { t.dispatchEvent(ev('beforeinput')); t.value += key; t.dispatchEvent(ev('input')); }
    }
    document.activeElement.dispatchEvent(ev('keyup', { key }));
    await sleep(every);
  }
}
export async function key(k, el = document.activeElement) { el.dispatchEvent(ev('keydown', { key: k })); (el.isConnected ? el : document.body).dispatchEvent(ev('keyup', { key: k })); await sleep(30); }
export function fill(el, v) { el.focus(); el.value = v; el.dispatchEvent(ev('input')); }
export function pickOption(el, v) { el.focus(); el.value = v; el.dispatchEvent(ev('input')); el.dispatchEvent(ev('change')); }
