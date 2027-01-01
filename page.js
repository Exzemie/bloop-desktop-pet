'use strict';
// A page without a browser: just enough of the DOM for renderer.js to run in plain Node (see headless.js). It keeps the
// tree and the listeners; there is no layout and no drawing. Anything missing here fails loudly in test/headless.test.js.
const VOID = new Set(['meta', 'link', 'input', 'br', 'img', 'path']);

class Style {
  setProperty(k, v) { this[k] = String(v); }
  removeProperty(k) { delete this[k]; }
  getPropertyValue(k) { return this[k] || ''; }
}

let ids = 0;
class Node_ {
  constructor(doc, tag) {
    Object.defineProperty(this, 'doc', { value: doc || this });
    this.uid = ++ids;
    this.tag = tag; // '' for text, '#' for a fragment
    this.kids = [];
    this.parentNode = null;
    this.listeners = {};
    this.dataset = {};
    this.style = new Style();
    this.attrs = {};
    this.cls = '';
    this.id = '';
    this.json = undefined;
    this.scrollTop = this.scrollHeight = this.clientHeight = this.offsetWidth = 0;
  }
  // json: this node as last sent (headless.js), until it or something in it changes
  touched() { for (let n = this; n; n = n.parentNode) n.json = undefined; this.doc.touch(); }
  get tagName() { return this.tag.toUpperCase(); }
  get className() { return this.cls; }
  set className(v) { this.cls = String(v); this.touched(); }
  get classList() {
    const all = () => this.cls.split(/\s+/).filter(Boolean);
    const set = (l) => { this.className = [...new Set(l)].join(' '); };
    return {
      add: (...c) => set([...all(), ...c]), remove: (...c) => set(all().filter((x) => !c.includes(x))), contains: (c) => all().includes(c),
      toggle: (c, on = !all().includes(c)) => { set(on ? [...all(), c] : all().filter((x) => x !== c)); return on; },
    };
  }
  get children() { return this.kids.filter((k) => k.tag); }
  get firstChild() { return this.kids[0] || null; }
  get lastChild() { return this.kids[this.kids.length - 1] || null; }
  get textContent() { return this.tag ? this.kids.map((k) => k.textContent).join('') : this.data; }
  set textContent(v) {
    v = v == null ? '' : String(v);
    if (!this.tag) this.data = v;
    else { this.clear(); if (v) this.put(this.doc.createTextNode(v)); }
    this.touched();
  }
  // our own drawings (the pet, icons) are only kept as text; nothing here reads into them
  get innerHTML() { return this.html || ''; }
  set innerHTML(v) { this.clear(); this.html = String(v); this.touched(); }
  clear() { for (const k of this.kids) k.parentNode = null; this.kids = []; this.html = ''; }
  put(node, before) {
    if (typeof node === 'string') node = this.doc.createTextNode(node);
    if (node.tag === '#') { for (const k of [...node.kids]) this.put(k, before); node.kids = []; return node; }
    node.remove();
    const at = before ? this.kids.indexOf(before) : -1;
    if (at < 0) this.kids.push(node); else this.kids.splice(at, 0, node);
    node.parentNode = this;
    this.touched();
    return node;
  }
  appendChild(n) { return this.put(n); }
  append(...l) { l.forEach((n) => this.put(n)); }
  insertBefore(n, before) { return this.put(n, before); }
  replaceChildren(...l) { this.clear(); this.append(...l); this.touched(); }
  remove() {
    if (!this.parentNode) return;
    const was = this.parentNode;
    was.kids = was.kids.filter((k) => k !== this);
    this.parentNode = null;
    was.touched();
  }
  contains(n) { for (; n; n = n.parentNode) if (n === this) return true; return false; }
  matches(sel) { return sel[0] === '.' ? this.classList.contains(sel.slice(1)) : sel[0] === '#' ? this.id === sel.slice(1) : this.tag === sel; }
  closest(sel) { for (let n = this; n; n = n.parentNode) if (n.tag && n.matches(sel)) return n; return null; }
  * walk() { for (const k of this.kids) { yield k; yield* k.walk(); } }
  querySelectorAll(sel) { return [...this.walk()].filter((n) => n.tag && n.matches(sel)); }
  querySelector(sel) { return this.querySelectorAll(sel)[0] || null; }
  setAttribute(k, v) { if (k === 'class') this.className = v; else if (k === 'id') this.id = String(v); else { this.attrs[k] = String(v); this.touched(); } }
  getAttribute(k) { return k === 'class' ? this.cls : k in this.attrs ? this.attrs[k] : null; }
  addEventListener(type, f) { (this.listeners[type] = this.listeners[type] || []).push(f); }
  removeEventListener(type, f) { this.listeners[type] = (this.listeners[type] || []).filter((x) => x !== f); }
  // Runs the listeners, here and on every parent. Returns false when one of them called preventDefault.
  fire(type, more) {
    const e = { type, target: this, defaultPrevented: false, preventDefault() { e.defaultPrevented = true; }, stopPropagation() { e.stopped = true; }, ...more };
    for (let n = this; n && !e.stopped; n = n.parentNode) for (const f of n.listeners[type] || []) this.doc.guard(f)(e);
    return !e.defaultPrevented;
  }
  requestSubmit() { this.fire('submit'); }
  focus() {} blur() {} select() {} setSelectionRange() {} scrollIntoView() {} setPointerCapture() {}
  getBoundingClientRect() { return { x: 0, y: 0, left: 0, top: 0, width: 0, height: 0 }; }
  get options() { return this.children.filter((k) => k.tag === 'option'); }
}
// what the user (or the page) can set on a control; a change is a change of the page
for (const [k, dflt] of Object.entries({ placeholder: '', type: '', title: '', min: '', max: '', step: '', disabled: false, maxLength: 0 })) {
  Object.defineProperty(Node_.prototype, k, { get() { return this['_' + k] === undefined ? dflt : this['_' + k]; }, set(v) { this['_' + k] = v; this.touched(); } });
}
Object.defineProperty(Node_.prototype, 'value', {
  get() { return this._value !== undefined ? this._value : this.tag === 'select' && this.options.length ? this.options[0].value : this.tag === 'option' ? this.textContent : ''; },
  set(v) { this._value = String(v == null ? '' : v); this.touched(); },
});

class Doc extends Node_ {
  // touch: called after every change. guard(f): f, but an error in it is reported instead of ending the app.
  constructor({ touch, guard }) {
    super(null, 'document');
    this.touch = touch;
    this.guard = guard;
    this.timeline = { currentTime: 0 };
    this.known = new Map(); // id -> where it was found last
  }
  createElement(tag) { return new Node_(this, tag.toLowerCase()); }
  createElementNS(_ns, tag) { return new Node_(this, tag); }
  createTextNode(s) { const n = new Node_(this, ''); n.data = String(s); return n; }
  createDocumentFragment() { return new Node_(this, '#'); }
  getElementById(id) {
    let n = this.known.get(id);
    if (!n || n.id !== id || !this.contains(n)) { n = this.querySelector('#' + id); this.known.set(id, n); }
    return n;
  }
  getAnimations() { return []; }
  elementFromPoint() { return null; }
  execCommand() { return false; }
  // Reads index.html: our own, simple HTML.
  load(html) {
    let at = this;
    for (const [, close, tag, attrs, text] of html.replace(/<!.*?>/g, '').matchAll(/<(\/?)([a-z][a-z0-9]*)((?:"[^"]*"|[^>"])*)>|([^<]+)/gi)) {
      if (text !== undefined) { if (text.trim()) at.put(this.createTextNode(text)); continue; }
      if (close) { at = at.parentNode || this; continue; }
      const n = this.createElement(tag);
      for (const [, k, v = ''] of attrs.matchAll(/([a-z-]+)(?:="([^"]*)")?/gi)) {
        if (k.startsWith('data-')) n.dataset[k.slice(5)] = v;
        else if (['placeholder', 'type', 'title', 'value', 'min', 'max'].includes(k)) n[k] = v;
        else n.setAttribute(k, v);
      }
      at.put(n);
      if (!VOID.has(n.tag) && !/\/\s*$/.test(attrs)) at = n;
    }
    this.documentElement = this.querySelector('html');
    this.head = this.querySelector('head');
    this.body = this.querySelector('body');
    this.touch();
  }
}

// A node as the Rust chat gets it: text, or { i: number, t: tag, c: classes, k: children } and what a control shows.
function plain(n) {
  if (!n.tag) return n.data;
  const o = { i: n.uid, t: n.tag };
  if (n.cls) o.c = n.cls;
  if (n.title) o.title = n.title;
  if (n.attrs['aria-label']) o.say = n.attrs['aria-label'];
  if (n.tag === 'select' || n.tag === 'datalist') { o.o = n.options.map((x) => [x.value, x.textContent]); if (n.id) o.id = n.id; if (n.tag === 'select') o.v = n.value; return o; }
  if (n.tag === 'input' || n.tag === 'textarea') {
    o.v = n.value; o.type = n.tag === 'textarea' ? 'area' : n.type || 'text';
    for (const k of ['min', 'max', 'step', 'placeholder', 'maxLength']) if (n[k] !== '' && n[k] !== 0) o[k] = n[k];
    if (n.attrs.list) o.list = n.attrs.list;
    return o;
  }
  if (n.disabled) o.disabled = true;
  if (n.kids.length) o.k = n.kids.filter((k) => !k.tag || !k.classList.contains('hidden')).map(plain);
  return o;
}

module.exports = { Doc, plain };
