// SPDX-License-Identifier: Apache-2.0
// The board's screen as it is now, drawn by the board's own code, and beside it how the connections do and what was measured.
// Only looks: apart from its own clock for timing the way, this page sends nothing.
import init, { View } from './monitor_web.js';
const fi = !new URLSearchParams(location.search).has('en'), $ = id => document.getElementById(id);
const T = fi ? { live: 'Suora yhteys', off: 'Laite ei ole yhteydessä', lost: 'Ei yhteyttä palvelimeen', demo: 'Teknologiademo, ei lääkinnällinen laite. Tältä sivulta vain katsellaan.', trends: 'Mittaushistoria', happened: 'Tapahtumat',
  way: 'Verkon viive laitteelta', way2: (a, b) => `laite–palvelin ${a}, palvelin–selain ${b} ms`, battery: 'Akku', charging: 'latautuu', left: 'jäljellä', source: 'Lähde', sim: 'Simulaattori', real: 'Anturi', radio: 'Bluetooth-anturi', loss: 'hukkunut', none: 'ei anturia', wifioff: 'ei yhteyttä', cut: 'yhteys poikki', search: 'Etsitään', gone: 'Irrotettu', nohist: 'Ei tallennettuja mittauksia tältä ajalta.', noev: 'Ei tapahtumia tältä ajalta.', nodb: 'Historiaa ei juuri nyt saada. Livekuva toimii silti.' }
: { live: 'Live', off: 'The board is not connected', lost: 'No connection to the server', demo: 'Technology demo, not a medical device. This page only looks.', trends: 'History', happened: 'Events',
  way: 'Network delay from the board', way2: (a, b) => `board–server ${a}, server–browser ${b} ms`, battery: 'Battery', charging: 'charging', left: 'left', source: 'Source', sim: 'Simulator', real: 'Sensor', radio: 'Bluetooth sensor', loss: 'lost', none: 'no sensor', wifioff: 'not connected', cut: 'link lost', search: 'Searching', gone: 'Let go', nohist: 'Nothing was recorded in this time.', noev: 'No events in this time.', nodb: 'History is not available just now. The live picture still works.' };
const NAMES = { HR: ['Syke', 'Heart rate', '/min', 0], SpO2: ['SpO₂', 'SpO₂', '%', 0], RESP: ['Hengitystaajuus', 'Respiration', '/min', 0], TEMP: ['Lämpötila', 'Temperature', '°C', 1], LUX: ['Valaistus', 'Light', 'lx', 0], BATTERY: ['Akku', 'Battery', '%', 0], WIFI: ['Wi-Fi-kenttä', 'Wi-Fi level', 'dBm', 0], BT: ['Bluetooth-kenttä', 'Bluetooth level', 'dBm', 0], BT_LOSS: ['Bluetooth-pakettihukka', 'Bluetooth packets lost', '%', 2], RTT: ['Laite–palvelin edestakaisin', 'Board–server round trip', 'ms', 0] };
const num = (v, d = 0) => v == null ? '–' : v.toLocaleString(fi ? 'fi-FI' : 'en-GB', { minimumFractionDigits: d, maximumFractionDigits: d }).replace('-', '−');
const el = (tag, text, cls) => { const e = document.createElement(tag); if (text != null) e.textContent = text; if (cls) e.className = cls; return e; };
document.documentElement.lang = fi ? 'fi' : 'en'; $('demo').textContent = T.demo; $('trends').textContent = T.trends; $('happened').textContent = T.happened;

const wasm = await init(), view = new View(fi), ctx = $('screen').getContext('2d', { alpha: false, desynchronized: true });
let ws, board, state = null, net = { online: false, rtt_ms: null }, rtt = null, heard = 0, open = false, tries = 0;

function link() {
  const on = open && net.online && performance.now() - heard < 3000;
  $('link').textContent = on ? T.live : open ? T.off : T.lost; $('link').className = on ? 'good' : 'bad';
  return on;
}
function connect() {
  const s = ws = new WebSocket(`${location.protocol === 'http:' ? 'ws' : 'wss'}://${location.host}/live?board=${encodeURIComponent(board)}`);
  let timer, answered = performance.now();
  s.onopen = () => { open = true; tries = 0; const ask = () => { if (performance.now() - answered > 8000) return s.close(); s.send('p' + performance.now()); }; ask(); timer = setInterval(ask, 2000); };
  s.onmessage = ({ data }) => {
    if (s !== ws) return;
    const now = performance.now();
    if (data[0] === 'p') { answered = now; const r = now - +data.slice(1); rtt = rtt == null ? r : rtt * .7 + r * .3; return; }
    if (data.startsWith('{"t":"state"')) { state = JSON.parse(data); heard = now; }
    else if (data.includes('"t":"net"')) { net = JSON.parse(data); if (!net.online) state = null; return; }
    view.line(data, now);
  };
  s.onclose = async () => {
    clearInterval(timer); if (s !== ws) return;
    open = false; rtt = null; link();
    await new Promise(r => setTimeout(r, Math.min(300 * 2 ** tries++, 5000)));
    if (s !== ws) return;
    // the sign-in may have run out: the page itself is then sent to sign in again; or the page has a newer version
    try { const r = await fetch('api/boards', { redirect: 'manual' }); if (r.type === 'opaqueredirect' || r.ok && r.headers.get('x-page') !== version) return location.reload(); } catch { /* the network is away */ }
    if (s === ws) connect();
  };
}
function frame() {
  const now = performance.now(), d = new Date();
  view.frame(now, d.getHours(), d.getMinutes());
  ctx.putImageData(new ImageData(new Uint8ClampedArray(wasm.memory.buffer, view.pixels(), 480 * 800 * 4), 480, 800), 0, 0);
  requestAnimationFrame(frame);
}

function tiles() {
  const on = link(), s = on ? state : null, out = [];
  const tile = (name, value, more) => { const t = el('div', null, 'tile'); t.append(el('span', name), el('b', value), el('small', more || '\u00a0')); out.push(t); };
  const way = on && net.rtt_ms != null && rtt != null ? (net.rtt_ms + rtt) / 2 : null;
  tile(T.way, way == null ? '–' : `${num(way)} ms`, way == null ? '' : T.way2(num(net.rtt_ms / 2), num(rtt / 2)));
  tile(T.source, !s ? '–' : s.source === 'live' ? T.real : T.sim, s && (s.source === 'live' && !s.link ? T.cut : s.source_version));
  const b = s?.battery; tile(T.battery, b ? `${b.percent} %` : '–', b && (b.charging ? T.charging : b.minutes_left ? `${T.left} ~${b.minutes_left < 120 ? b.minutes_left + ' min' : Math.floor(b.minutes_left / 60) + ' h'}` : ''));
  const w = s?.wifi; tile('Wi-Fi', w?.dbm != null ? `${num(w.dbm)} dBm` : '–', w && !w.connected ? T.wifioff : '');
  for (const x of s?.sensors ?? []) tile(`${T.radio} ${x.id.slice(-4)}`, x.link ? x.dbm != null ? `${num(x.dbm)} dBm` : '–' : x.given_up ? T.gone : T.search, x.link ? `${num(100 * x.lost / Math.max(1, x.sent), 2)} % ${T.loss}` : T.cut);
  if (!s?.sensors?.length) tile(T.radio, '–', s ? T.none : '');
  $('tiles').replaceChildren(...out);
}

const SPANS = [[.25, '15 min'], [1, '1 h'], [24, fi ? '1 vrk' : '1 d'], [168, fi ? '7 vrk' : '7 d']]; let hours = .25;
const svg = (tag, a) => { const e = document.createElementNS('http://www.w3.org/2000/svg', tag); for (const k in a) e.setAttribute(k, a[k]); return e; };
const clock = (t, sec) => new Date(t * 1000).toLocaleString(fi ? 'fi-FI' : 'en-GB', { ...(hours > 12 ? { day: 'numeric', month: 'numeric' } : {}), hour: '2-digit', minute: '2-digit', ...(sec ? { second: '2-digit' } : {}) });
function chart(name, rows, step, from, to, width) {
  const [what, id] = name.split(' '), of = id ? ` ${id.slice(-4)}` : '', [f0, e0, unit, dec] = NAMES[what] ?? [name, name, '', 1], [f, e] = [f0 + of, e0 + of], box = el('div', null, 'chart'), head = el('header'), say = el('span');
  const label = r => `${num(r[2], dec)} ${unit}${r[4] ? ' (sim)' : ''}`, last = rows.at(-1);
  say.textContent = label(last); head.append(el('span', fi ? f : e), say); box.append(head);
  const W = width, H = 104, L = 38, B = 16; let lo = Math.min(...rows.map(r => r[1])), hi = Math.max(...rows.map(r => r[3]));
  const least = dec ? .5 : 4; if (hi - lo < least) { const m = (hi + lo) / 2; lo = m - least / 2; hi = m + least / 2; if (rows.every(r => r[1] >= 0) && lo < 0) { hi -= lo; lo = 0; } }
  if (unit === '%' && hi > 100) { lo -= hi - 100; hi = 100; }
  const X = t => L + (t - from) / (to - from) * (W - L - 4), Y = v => 6 + (hi - v) / (hi - lo) * (H - B - 10), s = svg('svg', { viewBox: `0 0 ${W} ${H}`, preserveAspectRatio: 'none', role: 'img', 'aria-label': `${fi ? f : e}: ${num(lo, dec)}–${num(hi, dec)} ${unit}` });
  for (const v of [lo, hi]) { s.append(svg('line', { x1: L, x2: W - 4, y1: Y(v), y2: Y(v), stroke: 'var(--line)', 'vector-effect': 'non-scaling-stroke' })); const t = svg('text', { x: L - 5, y: Y(v) + 4, 'text-anchor': 'end' }); t.textContent = num(v, dec); s.append(t); }
  for (const [t, x, a] of [[from, L, 'start'], [to, W - 4, 'end']]) { const n = svg('text', { x, y: H - 2, 'text-anchor': a }); n.textContent = clock(t); s.append(n); }
  // a gap in the measurements stays a gap in the line
  const parts = []; for (const r of rows) { const p = parts.at(-1); if (p && r[0] - p.at(-1)[0] <= Math.max(step * 2.5, 12)) p.push(r); else parts.push([r]); }
  for (const p of parts) {
    s.append(svg('path', { d: 'M' + p.map(r => `${X(r[0])} ${Y(r[3])}`).join('L') + 'L' + p.toReversed().map(r => `${X(r[0])} ${Y(r[1])}`).join('L') + 'Z', fill: 'var(--mark)', opacity: .2 }));
    s.append(svg('path', { d: 'M' + p.map(r => `${X(r[0])} ${Y(r[2])}`).join('L') + (p.length === 1 ? 'h.01' : ''), fill: 'none', stroke: 'var(--mark)', 'stroke-width': 2, 'stroke-linejoin': 'round', 'stroke-linecap': 'round', 'vector-effect': 'non-scaling-stroke' }));
  }
  const cross = svg('line', { y1: 2, y2: H - B, stroke: 'var(--second)', 'vector-effect': 'non-scaling-stroke', visibility: 'hidden' }); s.append(cross);
  s.onpointermove = ev => { const r = s.getBoundingClientRect(), t = from + ((ev.clientX - r.left) / r.width * W - L) / (W - L - 4) * (to - from), n = rows.reduce((a, b) => Math.abs(b[0] - t) < Math.abs(a[0] - t) ? b : a);
    cross.setAttribute('x1', X(n[0])); cross.setAttribute('x2', X(n[0])); cross.setAttribute('visibility', 'visible'); say.textContent = `${clock(n[0], step < 60)}  ${label(n)}`; reading = true; };
  s.onpointerleave = () => { cross.setAttribute('visibility', 'hidden'); say.textContent = label(last); reading = false; };
  box.append(s); return box;
}
// the same words as on the board's screen
const ALARMS = { 1: ["Syke matala", "Heart rate low"], 2: ["Syke korkea", "Heart rate high"], 3: ["SpO₂ matala", "SpO₂ low"], 4: ["Hengitys harva", "Resp. rate low"], 5: ["Hengitys tiheä", "Resp. rate high"], 6: ["SpO₂ 2 matala", "SpO₂ 2 low"], 10: ["Syke: ei mittausta", "HR: no reading"], 11: ["SpO₂: ei mittausta", "SpO₂: no reading"], 12: ["Hengitys: ei mittausta", "RESP: no reading"], 13: ["Lämpö: ei mittausta", "TEMP: no reading"], 14: ["SpO₂ 2: ei mittausta", "SpO₂ 2: no reading"], 20: ["Radioyhteys poikki", "Radio link lost"], 21: ["Näyttö ei vastannut", "Screen did not answer"] };
function told({ kind, detail: d }) {
  const sim = d.source === 'sim' ? ' (sim)' : '';
  switch (kind) {
    case 'connected': return fi ? 'Laite yhdistyi palvelimeen' : 'The board connected';
    case 'disconnected': return fi ? `Laitteen yhteys katkesi (kesti ${num(d.after_s / 60)} min)` : `The board's connection ended (${num(d.after_s / 60)} min)`;
    case 'source': return (fi ? 'Lähde: ' : 'Source: ') + (d.source === 'live' ? T.real : T.sim);
    case 'sensor': return `${fi ? 'Anturi' : 'Sensor'} ${d.id.slice(-4)}: ${{ up: ['yhteys kunnossa', 'link up'], down: ['yhteys poikki, etsitään', 'link lost, searching'], 'given up': ['ei löytynyt, irrotettu', 'not found, let go'] }[d.link]?.[fi ? 0 : 1] ?? ''}`;
    case 'alarm': { const n = ALARMS[d.id]?.[fi ? 0 : 1] ?? (fi ? `Hälytys ${d.id}` : `Alarm ${d.id}`), p = { active: ['alkoi', 'started'], acknowledged: ['kuitattu laitteella', 'acknowledged on the board'], latched: ['jäi näkyviin', 'latched'], ended: ['päättyi', 'ended'] }[d.phase]; return `${n}: ${p ? p[fi ? 0 : 1] : d.phase}${sim}`; }
    default: return kind;
  }
}
let asked = 0, reading = false;
async function history() {
  const me = ++asked, h = hours; let d;
  try { const r = await fetch(`api/history?board=${encodeURIComponent(board)}&hours=${h}`, { redirect: 'manual' }); if (!r.ok) throw 0; d = await r.json(); }
  catch { if (me === asked) $('charts').replaceChildren(el('p', T.nodb, 'empty')); return; }
  if (me !== asked || reading) return;
  const width = parseFloat(getComputedStyle($('charts')).gridTemplateColumns) || 400;
  const to = Date.now() / 1000, from = to - h * 3600, order = Object.keys(NAMES), place = n => (order.indexOf(n.split(' ')[0]) + 99) % 99, names = Object.keys(d.values).sort((a, b) => (place(a) - place(b)) || a.localeCompare(b));
  $('charts').replaceChildren(...(names.length ? names.map(n => chart(n, d.values[n], d.step_s, from, to, width)) : [el('p', T.nohist, 'empty')]));
  const t = el('table'); for (const e of d.events) { const r = t.insertRow(); r.insertCell().textContent = clock(e.at, true); r.insertCell().textContent = told(e); }
  $('events').replaceChildren(d.events.length ? t : el('p', T.noev, 'empty'));
}
for (const [h, name] of SPANS) { const b = el('button', name); b.setAttribute('aria-pressed', h === hours); b.onclick = () => { hours = h; for (const o of $('spans').children) o.setAttribute('aria-pressed', o === b); history(); }; $('spans').append(b); }

const answer = await fetch('api/boards'), version = answer.headers.get('x-page'), boards = await answer.json();
const pick = b => { board = b; localStorage.board = b; state = null; net = { online: false }; const old = ws; connect(); old?.close(); history(); };
for (const b of boards) $('board').append(new Option(b.name, b.name));
$('board').onchange = e => pick(e.target.value);
if (boards.length) { const b = boards.find(b => b.name === localStorage.board) ?? boards.find(b => b.online) ?? boards[0]; $('board').value = b.name; pick(b.name); }
frame(); tiles(); setInterval(tiles, 500); let turned; addEventListener('resize', () => { clearTimeout(turned); turned = setTimeout(history, 300); }); setInterval(() => { if (!document.hidden) history(); }, 10_000);
document.addEventListener('visibilitychange', () => { if (!document.hidden) history(); });
