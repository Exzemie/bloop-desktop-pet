'use strict';
// Instant commands (idea from Freefall, MIT): a tiny English grammar matched before any model call.
// "scroll down 3", "page down", "again", "next tab", "go back", "reload", "undo", "find",
// "press ctrl+t", "type hello". A match becomes ordinary control tool calls that go through the
// same permission checks as the model's. Anything longer or task-like ("type a reply to Anna",
// "scroll down and click Save") returns null and goes to the model as before.

const REPEAT_MS = 15000;
const LINES_PER_STEP = 3;
const PAGE_LINES = 15;
// Words that make a phrase a task for the model rather than an instant command.
const TASKY = /\b(and|then|in|into|on|onto|to|with|for|from|at|about|after|before|until|so|that|which|if)\b|[,;:!?]/i;
const ARTICLE = /^(a|an|the|my|some|this|that|new)\b/i;
const POLITE = /^(?:please\s+|hey\s+bloop[,\s]+|bloop[,\s]+|can you\s+|could you\s+)+/i;
const NUM = { a: 1, one: 1, two: 2, three: 3, four: 4, five: 5 };

// One key chord each. Mac has no Alt+Left back or F5 reload, so those go to the model there.
const SHORTCUTS = {
  next_tab: { re: /^(?:(?:go|switch)\s+to\s+)?(?:the\s+)?next\s+tab$/i, win: 'ctrl+tab', mac: 'ctrl+tab' },
  prev_tab: { re: /^(?:(?:go|switch)\s+to\s+)?(?:the\s+)?prev(?:ious)?\s+tab$/i, win: 'ctrl+shift+tab', mac: 'ctrl+shift+tab' },
  find: { re: /^(?:find|find\s+(?:on|in)\s+(?:this\s+|the\s+)?page|(?:open|show)\s+(?:the\s+)?find(?:\s+bar)?)$/i, win: 'ctrl+f', mac: 'cmd+f' },
  back: { re: /^(?:go\s+)?back$/i, win: 'alt+left' },
  forward: { re: /^go\s+forward$/i, win: 'alt+right' }, // a bare "forward" could mean an email
  reload: { re: /^(?:reload|refresh)(?:\s+(?:the|this)\s+page)?$/i, win: 'f5' },
  undo: { re: /^undo(?:\s+(?:that|it|this))?$/i, win: 'ctrl+z', mac: 'cmd+z' },
};

function quoted(s) {
  const m = /^(["'“])([\s\S]*)(["'”])$/.exec(s.trim());
  return m && s.trim().length >= 2 ? m[2] : null;
}

// -> { tool, args, label } or null. lastScroll: { at, amount } of the last instant scroll.
function match(text, { lastScroll = null, now = Date.now(), platform = process.platform } = {}) {
  let t = String(text || '').trim().replace(POLITE, '').replace(/[.!]+$/, '').replace(/\s+please$/i, '').trim();
  if (!t || t.length > 200 || /\n/.test(t)) return null;
  const scroll = (amount, label) => ({ tool: 'mouse_scroll', args: { amount: Math.max(-50, Math.min(50, amount)) }, label });

  let m = /^scroll\s+(up|down)(?:\s+(?:by\s+)?(\d{1,2})(?:\s+(?:times|notches|steps|lines))?|\s+(a\s+(?:little\s+)?bit|a\s+little|a\s+lot|more))?$/i.exec(t);
  if (m) {
    const sign = m[1].toLowerCase() === 'up' ? -1 : 1;
    const lines = m[2] ? Number(m[2]) * LINES_PER_STEP : m[3] ? (/lot/i.test(m[3]) ? 15 : /more/i.test(m[3]) ? 9 : 3) : 9;
    return scroll(sign * lines, 'Scrolled ' + m[1].toLowerCase());
  }
  m = /^(?:page\s+(up|down)|(?:scroll|go)\s+(up|down)\s+(?:a|one)\s+(?:full\s+)?page)$/i.exec(t);
  if (m) { const dir = (m[1] || m[2]).toLowerCase(); return scroll((dir === 'up' ? -1 : 1) * PAGE_LINES, 'Scrolled ' + dir + ' a page'); }
  m = /^(?:(again|once\s+more|keep\s+going|keep\s+scrolling|scroll\s+more|more)|((?:a\s+)?(?:little|tiny|bit)(?:\s+bit)?\s+more))$/i.exec(t);
  if (m) {
    if (!lastScroll || now - lastScroll.at > REPEAT_MS) return null; // nothing recent to repeat: let the model decide
    const amount = m[2] ? Math.sign(lastScroll.amount) * Math.max(1, Math.round(Math.abs(lastScroll.amount) / 2)) : lastScroll.amount;
    return scroll(amount, 'Scrolled ' + (amount < 0 ? 'up' : 'down') + ' again');
  }

  const mac = platform === 'darwin';
  for (const s of Object.values(SHORTCUTS)) {
    const keys = mac ? s.mac : s.win;
    if (keys && s.re.test(t)) return { tool: 'press_keys', args: { keys }, label: 'Pressed ' + keys };
  }

  m = /^press\s+(\S+(?:\s*\+\s*\S+)*)$/i.exec(t);
  if (m) { const keys = m[1].replace(/\s+/g, '').toLowerCase(); return { tool: 'press_keys', args: { keys }, label: 'Pressed ' + keys }; }

  m = /^type\s+([\s\S]+)$/i.exec(t);
  if (m) {
    const q = quoted(m[1]);
    const body = q != null ? q : m[1];
    if (!body || body.length > 500) return null;
    if (q == null && (TASKY.test(body) || ARTICLE.test(body))) return null; // "type a reply to Anna" is a task
    return { tool: 'type_text', args: { text: body }, label: 'Typed "' + body.slice(0, 60) + '"' };
  }
  return null;
}

module.exports = { match, REPEAT_MS };
