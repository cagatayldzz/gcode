// Shared components. Every screen is composed from these, so a change here changes every screen that uses it.
const APP = window.PRODUCT_NAME || 'App';
const SCREENS = [];
// Register one screen under a group of the gallery.
const screen = (group, title, render) => SCREENS.push({ group, title, render });

// Simplified line icons standing in for the Kit's default (Lucide) set.
const ICONS = {
  activity: 'M22 12h-4l-3 9L9 3l-3 9H2', code: 'M16 18l6-6-6-6M8 6l-6 6 6 6', git: 'M6 3v12M18 9a3 3 0 100-6 3 3 0 000 6M6 21a3 3 0 100-6 3 3 0 000 6M18 9a9 9 0 01-9 9',
  term: 'M4 17l6-6-6-6M12 19h8', ext: 'M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z', note: 'M14 3H6v18h12V7zM14 3v4h4M9 13h6M9 17h6',
  search: 'M11 18a7 7 0 100-14 7 7 0 000 14M21 21l-5-5', plus: 'M12 5v14M5 12h14', x: 'M6 6l12 12M18 6L6 18', down: 'M6 9l6 6 6-6', right: 'M9 6l6 6-6 6',
  file: 'M14 3H6v18h12V7zM14 3v4h4', folder: 'M3 6h6l2 3h10v11H3z', check: 'M20 6L9 17l-5-5', gear: 'M12 9a3 3 0 100 6 3 3 0 000-6M12 2v3M12 19v3M2 12h3M19 12h3M5 5l2 2M17 17l2 2M5 19l2-2M17 7l2-2',
  send: 'M12 19V5M5 12l7-7 7 7', clip: 'M20 11l-8 8a5 5 0 01-7-7l9-9a3 3 0 015 5l-9 9a1 1 0 01-2-2l8-8', shield: 'M12 3l8 3v6c0 5-4 8-8 9-4-1-8-4-8-9V6z',
  refresh: 'M21 12a9 9 0 11-3-7l3 3M21 3v5h-5', more: 'M5 12h.01M12 12h.01M19 12h.01', panel: 'M3 4h18v16H3zM15 4v16', bottom: 'M3 4h18v16H3zM3 15h18',
  globe: 'M12 21a9 9 0 100-18 9 9 0 000 18M3 12h18M12 3c3 3 3 15 0 18M12 3c-3 3-3 15 0 18', phone: 'M7 3h10v18H7zM11 18h2', funnel: 'M3 4h18l-7 9v7l-4-2v-5z',
  gauge: 'M12 14l4-4M4 19a9 9 0 1116 0', clock: 'M12 21a9 9 0 100-18 9 9 0 000 18M12 7v5l3 2', trash: 'M4 7h16M9 7V4h6v3M6 7l1 14h10l1-14', list: 'M8 6h13M8 12h13M8 18h13M3 6h.01M3 12h.01M3 18h.01',
};
const icon = (name) => `<svg class="i" viewBox="0 0 24 24"><path d="${ICONS[name] || ICONS.file}"/></svg>`;

// Atoms. A button label is prefixed: "!" primary, "~" destructive, "." ghost, "-" disabled.
const btn = (label) => {
  const kind = { '!': ' p', '~': ' d', '.': ' g', '-': ' off' }[label[0]];
  return `<span class="btn${kind || ''}">${kind ? label.slice(1) : label}</span>`;
};
const btns = (...labels) => `<div class="row end wrap">${labels.map(btn).join('')}</div>`;
const ib = (name) => `<span class="btn g">${icon(name)}</span>`;
const muted = (text) => `<div class="muted sm">${text}</div>`;
const chip = (text) => `<span class="chip">${text}</span>`;
const input = (text, extra = '') => `<div class="input">${text}<span class="grow"></span>${extra}</div>`;
const field = (label, value) => `<div class="col" style="gap:4px"><div class="sm b">${label}</div>${input(value)}</div>`;
const area = (text, height = 80) => `<div class="input" style="align-items:flex-start;height:${height}px">${text}</div>`;
const sw = (on) => `<span class="sw${on ? ' on' : ''}"></span>`;
const check = (label, on) => `<div class="row"><span class="box${on ? ' on' : ''}"></span>${label}</div>`;
const tabs = (items, active = 0) => `<div class="row">${items.map((t, i) => `<span class="btn${i === active ? '' : ' g'}">${t}</span>`).join('')}</div>`;
// A list row: [icon, label, trailing text, selected].
const item = ([ic, label, right = '', on]) => `<div class="item${on ? ' on' : ''}">${ic ? icon(ic) : ''}<span class="grow cut">${label}</span><span class="muted sm">${right}</span></div>`;
const list = (rows) => rows.map(item).join('');
// Cards of titled rows: [title, description, control].
const card = (heading, rows) => `<div class="col" style="gap:6px">${heading ? `<div class="b">${heading}</div>` : ''}<div class="cardbox">${rows
  .map(([t, d, c = '']) => `<div class="set"><div class="grow"><div>${t}</div>${d ? muted(d) : ''}</div>${c}</div>`).join('')}</div></div>`;
const empty = (ic, title, text = '', action = '') => `<div class="col center grow pad">${icon(ic)}<div class="b">${title}</div>${muted(text)}${action ? btn(action) : ''}</div>`;
// Code and diff lines: a leading "+" or "-" colors the line.
const code = (lines) => `<div class="code">${lines
  .map((l, i) => `<div class="${l[0] === '+' ? 'a' : l[0] === '-' ? 'r' : ''}"><i>${i + 1}</i><span>${l.replace(/</g, '&lt;')}</span></div>`).join('')}</div>`;
const term = (lines) => `<div class="term">${lines.join('\n')}</div>`;
const bar = (label, percent, note = '') => `<div class="col" style="gap:4px"><div class="row sm"><span class="grow">${label}</span><span class="muted">${note || percent + '%'}</span></div><div class="bar"><span style="width:${percent}%"></span></div></div>`;
const menu = (entries, x, y) => `<div class="menu" style="left:${x}px;top:${y}px">${entries.map((e) => (e === '-' ? '<hr>' : `<div class="item">${e}</div>`)).join('')}</div>`;
const toast = (title, text, actions = []) => `<div class="toast cardbox pad col"><div class="b">${title}</div>${muted(text)}${actions.length ? btns(...actions) : ''}</div>`;

// Window shell: the left column (lights, rail, side view), the title band and the page.
const RAIL = ['activity', 'code', 'git', 'term', 'ext', 'note'];
const projectSwitch = `<div class="chip" style="padding:5px 10px">${icon('folder')} storefront ${icon('down')} │ ${icon('git')} main ${icon('down')} │ ↑ 2</div>`;
function app({ active = 'code', side = '', band = '', main = '', over = '' } = {}) {
  return `<div class="win"><div class="left"><div class="lights"><i></i><i></i><i></i><span class="grow"></span>${projectSwitch}</div><div class="leftbody"><div class="rail">${RAIL
    .map((r) => `<b class="${r === active ? 'on' : ''}">${icon(r)}</b>`).join('')}<span class="grow"></span><b>${icon('gear')}</b></div><div class="side">${side}</div></div></div><div class="main"><div class="band">${band}</div><div class="body">${main}</div></div>${over}</div>`;
}
// A modal drawn over a dimmed page. Omit the title for dialogs that bring their own header.
const modal = (title, body, width = 480, page = BASE()) => page.replace(/<\/div>$/, () => `<div class="scrim"><div class="dialog" style="width:${width}px">${title ? `<div class="row"><b class="grow">${title}</b>${ib('x')}</div>` : ''}${body}</div></div></div>`);
// A confirmation: title, description and the confirming button.
const confirmBox = (title, text, ok, extra = '', page = BASE()) => modal('', `<div class="b">${title}</div>${muted(text)}${extra}${btns('Cancel', ok)}`, 440, page);
// A picker: a search field over a list.
const picker = (title, placeholder, rows, footer = '') => modal(title, `${input(icon('search') + placeholder)}<div>${list(rows)}</div>${footer}`, 560);
