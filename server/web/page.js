// SPDX-License-Identifier: Apache-2.0
// Each hub is a panel as wide as the page: itself on the left, the sensors paired to it on the right. A sensor's panel moves to
// the hub that has it. The hub's screen is drawn by the hub's own code. What may be asked of a hub, it tells itself; its alarms
// are handled on the device only.
import { Radar } from './map.js';
const fi = !new URLSearchParams(location.search).has('en'), $ = id => document.getElementById(id);
const S = fi ? { title: 'i.MX-hubit', server: 'Yhteys palvelimeen', noserver: 'Ei yhteyttä palvelimeen', demo: 'Teknologiademo. Hälytyksiä hoidetaan vain laitteella.', live: 'Suora yhteys', off: 'Ei yhteyttä laitteeseen', hub: 'Hubi', screen: 'Näyttö', lamp: (p, f) => p ? `Hälytysvalo: ${{ high: 'punainen', medium: 'keltainen', low: 'syaani' }[p] ?? p}${f ? ', vilkkuu' : ''}` : 'Hälytysvalo: ei pala', history: 'Mittaushistoria', events: 'Tapahtumat', log: 'Loki', program: 'Ohjelma', remote: 'Etäkäyttö',
  low: 'vähissä', drained: 'loppumassa', was: p => `akku oli ${p} %`, battery: 'Akku', left: 'jäljellä', charging: 'latautuu', full: 'täynnä', fullin: 'täynnä', delay: 'Verkon viive', source: 'Lähde', version: 'Ohjelmaversio', wifioff: 'ei yhteyttä', sim: 'Simulaattori', none: 'ei anturia', simtext: 'Simuloitu data', nosensor: 'Ei kytkettyjä antureita. Pariton anturi löytyy sivun alareunasta, jos se kuuluu.',
  loose: 'Vapaat anturit', link: 'Yhteys', signal: 'Voimakkuus', lost: 'Paketteja hukkunut', cut: 'yhteys poikki, etsitään', gone: 'ei löytynyt', nohist: 'Ei tallennettuja mittauksia tältä ajalta.', noev: 'Ei tapahtumia tältä ajalta.', nodb: 'Historiaa ei juuri nyt saada. Livekuva toimii silti.', heardby: 'Kuuluu hubeihin', nobody: 'Ei kuulu enää',
  st: { stale: 'vanhentunut', sensor_off: 'anturi irti', invalid: 'ei kelpaa', too_old: 'ei tuoretta tietoa', questionable: 'epävarma' }, alarms: n => n === 1 ? '1 hälytys' : `${n} hälytystä`,
  pair: h => `Parita: ${h}`, move: h => `Siirrä: ${h}`, release: 'Irrota', camera: 'Avaa QR-paritus', close: 'Sulje QR-paritus', show: 'Näytä mikä laite', update: v => `Päivitä versioon ${v}`, restart: 'Käynnistä uudelleen', picture: 'Tallenna kuva', getlog: 'Hae loki', savelog: 'Tallenna loki',
  sure: h => `Käynnistetäänkö ${h} uudelleen? Mittaus katkeaa hetkeksi.`, blocked: { sensor: 'Päivitys odottaa: irrota ensin anturit.', battery: 'Päivitys odottaa: akku on vähissä.' },
  is: { asked: 'Pyyntö lähti', looking: 'QR-paritus auki laitteella', connecting: 'Yhdistetään anturiin', done: 'Valmis', unknown: 'Hubit eivät tunne anturia. Parita se ensin QR-koodilla.', not_found: 'Anturia ei löytynyt', refused: 'Anturi ei hyväksynyt paritusta', full: 'Hubissa on jo suurin määrä antureita', no_camera: 'Kamera ei käynnistynyt', updating: 'Hubin päivitys on kesken', closed: 'Paritus päättyi', no: 'Hubi ei salli tätä nyt', alarm: 'Hubissa on hälytys. Hoida se ensin laitteella.', failed: 'Pyyntö ei mennyt perille' },
  map: 'Etäisyydet', from: 'Keskellä', note: 'Etäisyys on arvio mainosviestien voimakkuudesta: seinä, käsi tai laitteen asento muuttaa sitä helposti kaksinkertaiseksi. Suunta ei ole todellinen. Leveä vaalea jana näyttää epävarmuuden ja viiva anturin viime hetkien kulun.' }
: { title: 'i.MX hubs', server: 'Connected to the server', noserver: 'No connection to the server', demo: 'Technology demo. Alarms are handled on the device only.', live: 'Live', off: 'The device is not connected', hub: 'Hub', screen: 'Screen', lamp: (p, f) => p ? `Alarm lamp: ${{ high: 'red', medium: 'yellow', low: 'cyan' }[p] ?? p}${f ? ', flashing' : ''}` : 'Alarm lamp: off', history: 'History', events: 'Events', log: 'Log', program: 'Program', remote: 'Remote use',
  low: 'low', drained: 'nearly empty', was: p => `battery was at ${p} %`, battery: 'Battery', left: 'left', charging: 'charging', full: 'full', fullin: 'full in', delay: 'Network delay', source: 'Source', version: 'Version', wifioff: 'not connected', sim: 'Simulator', none: 'no sensor', simtext: 'Simulated data', nosensor: 'No sensors paired. One that is heard but free is at the foot of the page.',
  loose: 'Free sensors', link: 'Link', signal: 'Strength', lost: 'Packets lost', cut: 'link lost, searching', gone: 'not found', nohist: 'Nothing was recorded in this time.', noev: 'No events in this time.', nodb: 'History is not available just now. The live picture still works.', heardby: 'Heard by', nobody: 'Not heard any more',
  st: { stale: 'old', sensor_off: 'sensor off', invalid: 'not valid', too_old: 'nothing recent', questionable: 'uncertain' }, alarms: n => n === 1 ? '1 alarm' : `${n} alarms`,
  pair: h => `Pair to ${h}`, move: h => `Move to ${h}`, release: 'Let go', camera: 'Open QR pairing', close: 'Close QR pairing', show: 'Show which device', update: v => `Update to ${v}`, restart: 'Restart', picture: 'Save picture', getlog: 'Get log', savelog: 'Save log',
  sure: h => `Restart ${h}? Measuring stops for a moment.`, blocked: { sensor: 'The update waits: let the sensors go first.', battery: 'The update waits: the battery is low.' },
  is: { asked: 'Asked', looking: 'QR pairing is open on the device', connecting: 'Connecting to the sensor', done: 'Done', unknown: 'The hubs do not know this sensor. Pair it with its QR code first.', not_found: 'The sensor was not found', refused: 'The sensor refused', full: 'The hub has as many sensors as it can', no_camera: 'The camera did not start', updating: 'The hub is being updated', closed: 'Pairing ended', no: 'The hub does not allow this now', alarm: 'The hub has an alarm. Handle it on the device first.', failed: 'The request did not get through' },
  map: 'Distances', from: 'In the middle', note: 'Distance is a guess from the strength of advertisements: a wall, a hand or the way a device lies easily doubles it. The direction is not real. The wide pale bar shows how uncertain it is, and the line where the sensor has been of late.' };
const NAMES = { BATTERY: ['Akku', 'Battery', '%', 0], WIFI: ['Wi-Fi-kenttä', 'Wi-Fi level', 'dBm', 0], ADV: ['Mainoksen voimakkuus', 'Advertisement level', 'dBm', 0], BATTERY_MA: ['Akun virta', 'Battery current', 'mA', 0], BATTERY_MV: ['Akun jännite', 'Battery voltage', 'mV', 0], BATTERY_C: ['Akun lämpö', 'Battery temperature', '°C', 0], BATTERY_FULL_MIN: ['Arvio täyteen', 'Estimate until full', 'min', 0], BT: ['Bluetooth-kenttä', 'Bluetooth level', 'dBm', 0], BT_LOSS: ['Bluetooth-pakettihukka', 'Bluetooth packets lost', '%', 2], RTT: ['Laite–palvelin edestakaisin', 'Board–server round trip', 'ms', 0] };
const N = fi ? { title: 'Lähistöllä', sensor: 'Anturi', here: 'vieressä', near: 'lähellä', room: 'samassa tilassa', far: 'kaukana', silent: s => `ei kuulu ${s}`, d: 'pv', a: 'hubi',
  free: () => 'Vapaa', in_use: (h, t, q) => `Käytössä: ${h}${q}, ${t}`, lost: (h, t) => `Yhteys katkesi ${t} sitten: ${h}`, let_go: (h, t) => `Vapaa ${t}, oli: ${h}`, untold: 'Ohjelma ei kerro tilaansa', mine: 'Paritettu tähän laitteeseen', q: [', hyvä yhteys', ', heikko yhteys', ', yhteys katkeamassa'], sensors: n => n === 0 ? 'Ei antureita' : n === 1 ? '1 anturi' : `${n} anturia`, battery: 'akku' }
: { title: 'Around here', sensor: 'Sensor', here: 'right here', near: 'near', room: 'in the same room', far: 'far', silent: s => `silent for ${s}`, d: 'd', a: 'a hub',
  free: () => 'Free', in_use: (h, t, q) => `In use: ${h}${q}, ${t}`, lost: (h, t) => `Link lost ${t} ago: ${h}`, let_go: (h, t) => `Free for ${t}, was: ${h}`, untold: 'Its program does not tell', mine: 'Paired to this board', q: [', good link', ', weak link', ', nearly lost'], sensors: n => n === 0 ? 'No sensors' : n === 1 ? '1 sensor' : `${n} sensors`, battery: 'battery' };
const span = s => s < 60 ? `${s} s` : s < 3600 ? `${Math.floor(s / 60)} min` : s < 172800 ? `${Math.floor(s / 3600)} h` : `${Math.floor(s / 86400)} ${N.d}`;
const F = fi ? { title: 'Anturien ohjelmat', now: 'Käytössä', fetching: v => `Haetaan versiota ${v}`, sending: (v, p) => `Versio ${v} siirtyy, ${p} %. Mittaus jatkuu.`, starting: v => `Versio ${v} käynnistyy`, back: v => `Versio ${v} ei toiminut. Edellinen palautui itsestään.`, failed: v => `Versiota ${v} ei otettu käyttöön. Mikään ei muuttunut.`, refused: 'Pyyntö ei mennyt perille. Yritä uudelleen.', kinds: { 'simg301-radio': 'Radiokortti SiMG301', 'pico-w-sensor': 'Anturi Pico W' } }
: { title: "Sensors' programs", now: 'In use', fetching: v => `Fetching version ${v}`, sending: (v, p) => `Version ${v} is on its way, ${p} %. Measuring goes on.`, starting: v => `Version ${v} starts`, back: v => `Version ${v} did not work. The one before came back by itself.`, failed: v => `Version ${v} was not taken. Nothing changed.`, refused: 'The request did not get through. Try again.', kinds: { 'simg301-radio': 'Radio board SiMG301', 'pico-w-sensor': 'Sensor Pico W' } };
let learned = {}; try { learned = JSON.parse(localStorage.names || '{}'); } catch { /* only names */ }
const learn = values => { let n = false; for (const v of values) { const w = [v.label.fi + (v.number ? ` #${v.number}` : ''), v.label.en + (v.number ? ` #${v.number}` : ''), v.show, v.decimals]; if (v.label.fi && String(learned[v.name]) !== String(w)) { learned[v.name] = w; n = true; } } if (n) localStorage.names = JSON.stringify(learned); };
const num = (v, d = 0) => v == null ? '–' : v.toLocaleString(fi ? 'fi-FI' : 'en-GB', { minimumFractionDigits: d, maximumFractionDigits: d }).replace('-', '−');
const el = (tag, text, cls) => { const e = document.createElement(tag); if (text != null) e.textContent = text; if (cls) e.className = cls; return e; };
const svg = (tag, a) => { const e = document.createElementNS('http://www.w3.org/2000/svg', tag); for (const k in a) e.setAttribute(k, a[k]); return e; };
const SPANS = [[.25, '15 min'], [1, '1 h'], [24, fi ? '1 vrk' : '1 d'], [168, fi ? '7 vrk' : '7 d']]; let hours = .25;
const clock = (t, sec) => new Date(t * 1000).toLocaleString(fi ? 'fi-FI' : 'en-GB', { ...(hours > 12 ? { day: 'numeric', month: 'numeric' } : {}), hour: '2-digit', minute: '2-digit', ...(sec ? { second: '2-digit' } : {}) });

const put = (e, text, cls) => { if (e.textContent !== text) e.textContent = text; if (cls != null && e.className !== cls) e.className = cls; };
/// Rebuilds a list only when it has changed, so that a button does not vanish under a finger.
const once = (e, what, make) => { const k = JSON.stringify(what); if (e.shown === k) return; const at = e.contains(document.activeElement) ? document.activeElement.dataset.key : null; e.shown = k; e.replaceChildren(...make()); if (at) e.querySelector(`[data-key="${CSS.escape(at)}"]`)?.focus(); };
/// A panel that can be folded; it stays as it was left.
function panel(key, cls, open, title, level = 'h3') {
  const box = el('details', null, `panel ${cls}`), head = el('summary'), body = el('div', null, 'body'); head.append(el(level, title)); box.append(head, body); keep(box, key, open); return { box, head, body };
}
function keep(box, key, open) { const was = localStorage['open ' + key]; box.open = was == null ? open : was === '1'; box.head = box.querySelector('summary'); box.addEventListener('click', e => { if (box.head.contains(e.target)) setTimeout(() => { localStorage['open ' + key] = box.open ? '1' : '0'; }); }); }
const button = (text, act, key) => { const b = el('button', text); b.type = 'button'; b.onclick = act; b.dataset.key = key ?? text; return b; };
const save = (name, blob) => { const a = el('a'); a.href = URL.createObjectURL(blob); a.download = name; a.click(); setTimeout(() => URL.revokeObjectURL(a.href), 5000); };
const stamp = () => new Date().toLocaleString('sv-SE').replace(/[ :]/g, '-');
/// Below LOW a hub does not take an update either (hubd).
const LOW = 20, DRAINED = 10, power = b => !b || b.charging || b.percent >= LOW ? '' : b.percent < DRAINED ? 'drained' : 'low';
const post = (path, body) => fetch(path, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) });

document.documentElement.lang = fi ? 'fi' : 'en'; document.title = S.title;
put($('title'), S.title); put($('demo'), S.demo); put($('map-title'), S.map); put($('map-note'), S.note); put($('loose-title'), S.loose);
for (const p of [$('map'), $('loose')]) keep(p, p.dataset.key, true);

// the drawing program has one screen: each hub has a program of its own, compiled once
const drawing = WebAssembly.compileStreaming(fetch('monitor_web_bg.wasm'));
async function screen(n) { const m = await import(`./monitor_web.js?${n}`), wasm = await m.default({ module_or_path: await drawing }); return { view: new m.View(fi), wasm }; }
const hubs = new Map(), sensors = new Map(); let files = [], version = null, reading = false;
const visible = new WeakSet(), eye = new IntersectionObserver(all => { for (const x of all) x.isIntersecting ? visible.add(x.target) : visible.delete(x.target); });
const seen = e => visible.has(e) && e.offsetParent !== null;

/// Measurements of the last hours, drawn while the panel is open.
class History {
  constructor(hub, key, which) {
    this.hub = hub; this.which = which; this.panel = panel(key, 'stack-panel', false, S.history); this.bar = el('div', null, 'spans'); this.charts = el('div', null, 'charts'); this.panel.body.classList.add('stack'); this.panel.body.append(this.bar, this.charts);
    for (const [h, name] of SPANS) { const b = button(name, () => { hours = h; for (const o of document.querySelectorAll('[data-hours]')) o.setAttribute('aria-pressed', +o.dataset.hours === h); refresh(true); }); b.dataset.hours = h; b.setAttribute('aria-pressed', h === hours); this.bar.append(b); }
    this.panel.box.addEventListener('toggle', () => { if (this.panel.box.open) refresh(true); });
  }
  draw(d) {
    if (!this.panel.box.open || !this.charts.offsetParent || reading) return;
    if (!d) return this.charts.replaceChildren(el('p', S.nodb, 'empty'));
    const width = parseFloat(getComputedStyle(this.charts).gridTemplateColumns) || 400, to = Date.now() / 1000, from = to - hours * 3600;
    const names = Object.keys(d.values).filter(n => this.which(n)).sort((a, b) => a.localeCompare(b));
    this.charts.replaceChildren(...(names.length ? names.map(n => chart(n, d.values[n], d.step_s, from, to, width)) : [el('p', S.nohist, 'empty')]));
  }
}

class Sensor {
  constructor(id) {
    this.id = id; this.hub = null; this.link = null; const sim = id.startsWith('sim '), p = this.panel = panel(`sensor ${id}`, 'sensor', true, sim ? S.simtext : `${N.sensor} ${id.slice(-4)}`); this.sim = sim;
    p.box.style.viewTransitionName = 's' + id.replace(/[^A-Za-z0-9]/g, '-');
    this.short = el('span'); this.how = el('span', null, 'end'); p.head.append(this.short, this.how);
    this.values = el('div', null, 'values'); this.wave = el('canvas', null, 'wave'); this.wave.hidden = true; this.facts = el('dl'); this.doing = el('div', null, 'doing'); this.said = el('p', null, 'said'); this.said.setAttribute('role', 'status');
    this.programs = panel(`program ${id}`, 'stack-panel', false, S.program); this.runs = el('span'); this.programs.head.append(this.runs); this.shelf = el('div', null, 'stack'); this.programs.body.append(this.shelf); this.programs.box.hidden = true;
    this.history = new History(null, `history ${id}`, n => this.gives.includes(n) || n.endsWith(' ' + id));
    p.body.append(this.values, this.wave, this.facts, this.doing, this.said, this.programs.box, this.history.panel.box); if (sim) this.doing.hidden = this.said.hidden = true; eye.observe(this.wave);
    this.gives = [];
  }
  show() {
    const hub = this.hub, s = hub?.state, x = this.link, heard = [...hubs.values()].map(h => [h, h.live() && h.state?.around?.find(a => a.id === this.id)]).filter(h => h[1] && h[1].heard_s < 15), told = heard[0]?.[1];
    this.gives = this.sim ? s?.values.map(v => v.name) ?? [] : x?.gives ?? [];
    const got = (s?.values ?? []).filter(v => this.gives.includes(v.name) && v.status !== 'not_measured');
    once(this.values, got.map(v => [v.name, v.value, v.status]), () => got.map(v => { const d = el('div'), b = el('b', v.value == null ? '–' : num(v.value, v.decimals)); b.append(el('small', v.value == null ? '' : ` ${v.show}`)); d.append(b, el('span', v.label[fi ? 'fi' : 'en'] + (v.number ? ` #${v.number}` : '') + (S.st[v.status] ? `, ${S.st[v.status]}` : ''))); return d; }));
    this.values.hidden = !got.length;
    const main = got[0], ok = this.sim || x?.link;
    put(this.short, main?.value != null ? `${num(main.value, main.decimals)} ${main.show}` : '');
    if (this.sim) { put(this.how, ''); this.facts.hidden = true; }
    else if (hub) { put(this.how, ok ? `${num(x.dbm)} dBm` : x?.given_up ? S.gone : S.cut, ok ? 'end good' : 'end bad'); once(this.facts, [x?.dbm, ok, x?.lost, told?.since_s], () => [el('dt', S.signal), el('dd', ok && x.dbm != null ? `${num(x.dbm)} dBm` : '–'), el('dt', S.lost), el('dd', x ? `${num(100 * x.lost / Math.max(1, x.sent), 2)} %` : '–'), ...(told?.since_s != null && ok ? [el('dt', S.link), el('dd', span(told.since_s))] : [])]); }
    else {
      put(this.how, heard.length ? '' : S.nobody, 'end');
      const by = told?.hub_name ?? (told?.hub ? `hub ${told.hub}` : N.a), note = !told ? '' : told.usage ? N[told.usage](by, span(told.since_s ?? 0), '') : N.untold;
      put(this.short, note); once(this.facts, heard.map(([h, a]) => [h.name, a.dbm]), () => heard.length ? [el('dt', S.heardby), el('dd', heard.map(([h, a]) => `${h.name} ${num(a.dbm)} dBm`).join(', '))] : []);
    }
    const can = [...hubs.values()].filter(h => h !== hub && h.live() && h.can('pair')), away = hub?.live() && hub.can('release');
    once(this.doing, [can.map(h => h.name), away, !!hub], () => [...can.map(h => button(hub ? S.move(h.name) : S.pair(h.name), () => h.ask('pair', this))), ...(away ? [button(S.release, () => hub.ask('release', this))] : [])]);
    const m = hub?.programs.get(this.id), own = m ? files.filter(f => f.target === m.target) : [];
    this.programs.box.hidden = !own.length;
    if (own.length) {
      const busy = ['fetching', 'sending', 'starting'].includes(m.phase); put(this.runs, m.version + (busy && m.next ? ` → ${m.next}${m.phase === 'sending' ? `, ${m.percent} %` : ''}` : ''));
      once(this.shelf, [m, own, hub.name], () => {
        const row = el('div', null, 'versions'), note = el('p', m.phase === 'runs' ? '' : F[m.phase]?.(m.next, m.percent) ?? '', 'said'), out = [row, note]; note.setAttribute('role', 'status');
        for (const f of own) { const on = f.version === m.version, b = button('', async () => { try { if (!(await post('api/firmware', { board: hub.name, sensor: m.sensor, target: m.target, version: f.version })).ok) throw 0; } catch { put(note, F.refused); } }, f.version); b.append(el('b', f.version), el('small', f.text?.[fi ? 'fi' : 'en'] ?? '')); b.setAttribute('aria-pressed', on); b.disabled = busy || on; row.append(b); }
        if (busy) { const p = el('progress'); p.max = 100; if (m.phase === 'sending' && m.percent) p.value = m.percent; p.setAttribute('aria-label', note.textContent); out.push(p); }
        return out;
      });
    }
  }
  /// The last eight seconds of its trace.
  trace(now) {
    const hub = this.hub, kinds = this.sim ? [...(hub?.waves.keys() ?? [])] : this.gives.filter(g => g[0] === '~').map(g => g.slice(1)), w = kinds.map(k => hub?.waves.get(k)).find(w => w?.length && w.at(-1).start_ms > now + hub.ahead - 9000);
    this.wave.hidden = !w; if (!w || !seen(this.wave)) return;
    const c = this.wave, scale = devicePixelRatio, W = Math.round(c.clientWidth * scale), H = Math.round(c.clientHeight * scale); if (c.width !== W || c.height !== H) { c.width = W; c.height = H; }
    const x = c.getContext('2d'), end = now + hub.ahead - 350, wide = 8000; x.clearRect(0, 0, W, H); x.strokeStyle = getComputedStyle(c).getPropertyValue('--mark'); x.lineWidth = 2 * scale; x.lineJoin = 'round'; x.beginPath();
    let last = null; for (const p of w) { const step = p.period_us / 1000; if (last != null && p.start_ms - last > 2.5 * step) last = null; for (let i = 0; i < p.samples.length; i++) { const t = p.start_ms + i * step, X = (1 - (end - t) / wide) * W, Y = (1 - p.samples[i] / 1000) * (H - 8 * scale) + 4 * scale; if (X < -20) { last = t; continue; } if (X > W) break; last == null ? x.moveTo(X, Y) : x.lineTo(X, Y); last = t; } }
    x.stroke();
  }
}

class Hub {
  constructor(name, i) {
    this.name = name; this.state = null; this.net = { online: false }; this.programs = new Map(); this.waves = new Map(); this.heard = 0; this.ahead = 0; this.rtt = null; this.open = false; this.tries = 0; this.asked = new Map(); this.logs = [];
    const p = this.panel = panel(`hub ${name}`, 'hub', i, name, 'h2'); this.how = el('span'); this.short = el('span'); this.power = el('span', null, 'power'); this.alarm = el('span', null, 'bad'); this.alarm.hidden = true; p.head.append(this.how, this.short, this.power, this.alarm);
    const me = panel(`me ${name}`, 'me', true, S.hub), column = el('div', null, 'column'); me.body.classList.add('stack');
    this.alarms = el('div', null, 'alarm'); this.facts = el('dl'); this.doing = el('div', null, 'doing'); this.said = el('p', null, 'said'); this.said.setAttribute('role', 'status');
    const screen = panel(`screen ${name}`, 'stack-panel', true, S.screen); this.canvas = el('canvas', null, 'screen'); this.canvas.width = 480; this.canvas.height = 800; this.canvas.setAttribute('role', 'img'); this.canvas.setAttribute('aria-label', `${S.screen}, ${name}`);
    this.ctx = this.canvas.getContext('2d', { alpha: false, desynchronized: true }); this.lamp = el('div', null, 'lamp'); this.lamp.setAttribute('role', 'img'); this.lampsays = el('small', null, 'lampsays'); screen.body.classList.add('stack'); screen.body.append(this.lamp, this.lampsays, this.canvas, button(S.picture, () => this.canvas.toBlob(b => save(`${name}-${stamp()}.png`, b)))); eye.observe(this.canvas);
    me.body.append(this.alarms, this.facts, this.doing, this.said, screen.box);
    this.list = el('div', null, 'sensors'); this.empty = el('p', S.nosensor, 'empty');
    this.history = new History(this, `history ${name}`, n => /^(BATTERY|WIFI|RTT|TEMP_|RAIL_|ADV )/.test(n));
    const ev = this.ev = panel(`events ${name}`, 'stack-panel', false, S.events); this.events = el('div', null, 'events'); ev.body.append(this.events); ev.box.addEventListener('toggle', () => refresh(true));
    const lg = this.lg = panel(`log ${name}`, 'stack-panel', false, S.log); this.logtext = el('div', null, 'events'); this.logbar = el('div', null, 'doing'); this.logbar.append(button(S.getlog, () => { this.logs = []; this.wants = true; this.ask('log'); }), button(S.savelog, () => save(`${name}-${stamp()}.log`, new Blob([this.logs.join('\n') + '\n'], { type: 'text/plain' })))); lg.body.classList.add('stack'); lg.body.append(this.logbar, this.logtext);
    column.append(this.empty, this.list, this.history.panel.box, ev.box, lg.box); p.body.append(me.box, column); $('hubs').append(p.box);
    this.view = null; this.connect();
  }
  live() { return this.open && this.net.online && performance.now() - this.heard < (this.state?.source === 'none' ? 12000 : 3000); } // without a sensor a hub speaks seldom
  can(what) { return !!this.state?.remote?.includes(what); }
  async ask(what, sensor) {
    const say = t => { for (const e of [this.said, sensor?.said]) if (e) put(e, sensor && e === this.said ? `${N.sensor} ${sensor.id.slice(-4)}: ${t}` : t); };
    if (what === 'restart' && !confirm(S.sure(this.name))) return;
    say(S.is.asked);
    try { const r = await post('api/remote', { board: this.name, what, ...(sensor ? { sensor: sensor.id } : {}) }); if (!r.ok) return say(r.status === 409 ? S.is.alarm : r.status === 403 ? S.is.no : S.is.failed); const { id } = await r.json(); this.asked.set(id, say); const early = this.early?.get(id); if (early) say(early); }
    catch { say(S.is.failed); }
  }
  connect() {
    const s = this.ws = new WebSocket(`${location.protocol === 'http:' ? 'ws' : 'wss'}://${location.host}/live?board=${encodeURIComponent(this.name)}`); let timer, answered = performance.now();
    s.onopen = () => { this.open = true; this.tries = 0; const ask = () => { if (performance.now() - answered > 8000) return s.close(); s.send('p' + performance.now()); }; ask(); timer = setInterval(ask, 2000); };
    s.onmessage = ({ data }) => {
      const now = performance.now();
      if (data[0] === 'p') { answered = now; const r = now - +data.slice(1); this.rtt = this.rtt == null ? r : this.rtt * .7 + r * .3; return; }
      const m = JSON.parse(data);
      switch (m.t) {
        case 'state': { const a = m.now_ms - now; this.ahead = Math.abs(a - this.ahead) > 5000 ? a : Math.max(a, this.ahead - .05); this.state = m; this.heard = now; learn(m.values); dirty = true; break; }
        case 'wave': { let w = this.waves.get(m.kind); if (!w) this.waves.set(m.kind, w = []); w.push(m); while (w.length > 1 && w[0].start_ms < m.start_ms - 9500 || w.length > 400) w.shift(); break; }
        case 'net': this.net = m; if (!m.online) { this.state = null; this.programs.clear(); this.waves.clear(); } dirty = true; return;
        case 'firmware_is': if (m.phase === 'gone') this.programs.delete(m.sensor); else this.programs.set(m.sensor, m); dirty = true; if (m.phase !== 'sending') setTimeout(refresh, 1500); return;
        case 'remote_is': { this.looking = m.phase === 'looking'; dirty = true; const t = S.is[m.phase] ?? m.phase, say = this.asked.get(m.id); if (say) say(t); else (this.early ??= new Map()).set(m.id, t); if (this.wants && this.logs.length) { this.wants = false; this.tell(); } setTimeout(refresh, 1500); return; }
        case 'remote_log': if (this.wants) this.logs.push(m.line); return;
      }
      this.view?.line(data, now);
    };
    s.onclose = async () => {
      clearInterval(timer); this.open = false; this.rtt = null; dirty = true;
      await new Promise(r => setTimeout(r, Math.min(300 * 2 ** this.tries++, 5000)));
      // the sign-in may have run out: the page itself is then sent to sign in again; or the page has a newer version
      try { const r = await fetch('api/boards', { redirect: 'manual' }); if (r.type === 'opaqueredirect' || r.ok && r.headers.get('x-page') !== version) return location.reload(); } catch { /* the network is away */ }
      this.connect();
    };
  }
  tell() { const t = el('table'); for (const l of this.logs) t.insertRow().insertCell().textContent = l; this.logtext.replaceChildren(t); this.logtext.scrollTop = this.logtext.scrollHeight; }
  show() {
    const on = this.live(), s = on ? this.state : null, b = s?.battery, w = s?.wifi, all = s?.alerts ?? [], mine = [...sensors.values()].filter(x => x.hub === this && !x.sim).length;
    // a hub that went silent with a low battery most likely ran out: it keeps its colour, and says how much there was
    if (b) this.kept = b; const p = power(this.kept), box = this.panel.box;
    for (const c of ['low', 'drained']) box.classList.toggle(c, p === c);
    put(this.how, on ? S.live : S.off + (p ? `, ${S.was(this.kept.percent)}` : ''), on ? 'good' : 'bad');
    const more = !b ? '' : b.charging ? b.percent >= 100 ? S.full : b.minutes_full ? `${S.charging}, ${S.fullin} ~${b.minutes_full <= 55 ? Math.ceil(b.minutes_full / 5) * 5 + ' min' : num(Math.ceil(b.minutes_full / 30) / 2, Math.ceil(b.minutes_full / 30) % 2) + ' h'}` : S.charging : b.minutes_left ? `${S.left} ~${b.minutes_left < 120 ? b.minutes_left + ' min' : Math.floor(b.minutes_left / 60) + ' h'}` : '';
    put(this.short, s ? N.sensors(mine) : '');
    this.power.hidden = !b; if (b) { put(this.power, [`${S.battery.toLowerCase()} ${b.percent} %`, p && S[p], (b.charging || p) && more].filter(Boolean).join(', ')); this.power.style.setProperty('--full', `${b.percent}%`); }
    this.alarm.hidden = this.alarms.hidden = !all.length || s.source === 'sim'; put(this.alarm, all.length ? S.alarms(all.length) : '');
    once(this.alarms, all.map(a => [a.text, a.phase]), () => all.map(a => el('p', a.text[fi ? 'fi' : 'en'])));
    const way = s && this.net.rtt_ms != null && this.rtt != null ? (this.net.rtt_ms + this.rtt) / 2 : null, fact = (k, v, m) => { const d = el('dd', v); if (m) d.append(el('br'), el('small', m)); return [el('dt', k), d]; };
    once(this.facts, [b, w, way && Math.round(way), s?.source, s?.source_version, s?.hub_version], () => !s ? [] : [...(b ? fact(S.battery, `${b.percent} %`, more) : []), ...(w ? fact('Wi-Fi', w.dbm != null ? `${num(w.dbm)} dBm` : S.wifioff) : []), ...fact(S.delay, way == null ? '–' : `${num(way)} ms`), ...fact(S.source, s.source === 'live' ? N.sensor : s.source === 'none' ? S.none : S.sim, s.source_version), ...fact(S.version, s.hub_version)]);
    this.facts.hidden = !s;
    // the hub's alarm lamp, as its own state tells it: colour and pace as on the device, and in words
    const lamp = s?.lamp ?? null, says = s ? S.lamp(lamp, !!s.lamp_flashing) : '', look = `lamp${lamp ? ` ${lamp}` : ''}${s?.lamp_flashing ? ' flash' : ''}`;
    if (this.lamp.className !== look) this.lamp.className = look; if (this.lamp.getAttribute('aria-label') !== says) this.lamp.setAttribute('aria-label', says); put(this.lampsays, says); this.lamp.hidden = this.lampsays.hidden = !s;
    const u = s?.update, new_ = u?.phase === 'available' && this.can('update') ? u : null, does = [this.looking ? 'close' : 'camera', 'show', 'restart'].filter(d => s && this.can(d));
    once(this.doing, [does, new_?.version, new_?.blocked], () => [...(new_ ? [Object.assign(button(S.update(new_.version), () => this.ask('update')), { disabled: !!new_.blocked })] : []), ...does.map(d => button(S[d], () => this.ask(d))), ...(new_?.blocked ? [el('p', S.blocked[new_.blocked] ?? '', 'empty')] : [])]);
    this.empty.hidden = !s || [...sensors.values()].some(x => x.hub === this); this.lg.box.hidden = !this.can('log') && !this.logs.length;
  }
  draw(now) {
    if (!seen(this.canvas)) return;
    if (!this.view) { this.making ??= screen(this.name).then(x => { this.view = x.view; this.wasm = x.wasm; }); return; }
    const d = new Date();
    this.view.frame(now, d.getHours(), d.getMinutes());
    this.ctx.putImageData(new ImageData(new Uint8ClampedArray(this.wasm.memory.buffer, this.view.pixels(), 480 * 800 * 4), 480, 800), 0, 0);
  }
}

/// Which hub has each sensor. A move is shown as one: the panel glides to its new place.
let dirty = true, moving = false;
function sort() {
  const at = new Map();
  for (const h of hubs.values()) {
    if (!h.live() || !h.state) continue;
    if (h.state.source === 'sim') at.set(`sim ${h.name}`, [h, null]);
    for (const x of h.state.sensors ?? []) { const was = at.get(x.id); if (!was || x.link && !was[1]?.link) at.set(x.id, [h, x]); }
    for (const a of h.state.around ?? []) if (a.sensor && a.heard_s < 60 && !at.has(a.id)) at.set(a.id, [null, null]);
  }
  // one that two hubs hear, but only the later one has
  const moves = [], gone = [];
  for (const [id, [hub, link]] of at) { let s = sensors.get(id); if (!s) { sensors.set(id, s = new Sensor(id)); s.fresh = true; } s.link = link; if (s.fresh || s.hub !== hub) moves.push([s, hub]); }
  for (const [id, s] of sensors) if (!at.has(id)) gone.push([id, s]);
  if (!moves.length && !gone.length) return;
  const go = () => {
    for (const [s, hub] of moves) { const glide = !s.fresh; s.hub = hub; s.fresh = false; s.history.hub = hub; s.history.panel.box.hidden = !hub; (hub?.list ?? $('loose-list')).append(s.panel.box); if (glide) { s.panel.box.classList.remove('came'); void s.panel.box.offsetWidth; s.panel.box.classList.add('came'); } }
    for (const [id, s] of gone) { s.panel.box.remove(); eye.unobserve(s.wave); sensors.delete(id); }
    render();
  };
  if (document.startViewTransition && !document.hidden && moves.some(m => !m[0].fresh)) { moving = true; const t = document.startViewTransition(go); t.finished.finally(() => { moving = false; }); setTimeout(() => { moving = false; }, 1500); } else go();
}
const radar = new Radar($('radar'), $('near')); let middle = localStorage.middle ?? null;
function map() {
  const can = [...hubs.values()].filter(h => h.live() && h.state?.around?.length); $('map').hidden = !can.length; if (!can.length) return;
  const c = can.find(h => h.name === middle) ?? can[0];
  once($('from'), [can.map(h => h.name), c.name], () => can.length < 2 ? [] : [el('span', S.from), ...can.map(h => { const b = button(h.name, () => { middle = localStorage.middle = h.name; dirty = true; }); b.setAttribute('aria-pressed', h === c); return b; })]);
  const hears = {}; for (const h of can) hears[h.name] = h.state.around.map(a => ({ id: a.id, name: a.name || `hub ${a.id}`, sensor: a.sensor, dbm: a.dbm, heard: a.heard_s, percent: hubs.get(a.name)?.kept?.percent, power: power(hubs.get(a.name)?.kept), usage: a.usage, owner: a.sensor ? sensors.get(a.id)?.hub?.name ?? (a.usage === 'in_use' || a.usage === 'lost' ? a.hub_name : null) : null, note: a.sensor ? a.usage ? N[a.usage](a.hub_name ?? (a.hub ? `hub ${a.hub}` : N.a), span(a.since_s ?? 0), '') : '' : a.sensors == null ? '' : N.sensors(a.sensors) }));
  put($('map-short'), c.name); if ($('map').open) radar.tell(c.name, hears, power(c.kept), c.kept?.percent);
}
function render() {
  for (const s of sensors.values()) s.show(); for (const h of hubs.values()) h.show(); map();
  const n = [...sensors.values()].filter(s => !s.hub).length; $('loose').hidden = !n; put($('loose-count'), n ? N.sensors(n) : '');
  const ok = [...hubs.values()].some(h => h.open); put($('link'), ok ? S.server : S.noserver, ok ? 'good' : 'bad');
}
let last = 0, ticked = 0;
function frame() {
  requestAnimationFrame(frame); const now = performance.now(); // not the frame's own time: a message may have come after that
  if (dirty && now - ticked > 120 || now - ticked > 500) { dirty = false; ticked = now; if (!moving) sort(); render(); }
  if (now - last < 30) return; last = now;
  for (const h of hubs.values()) h.draw(now); for (const s of sensors.values()) s.trace(now); if ($('map').open && !$('map').hidden && seen($('radar'))) radar.draw();
}
eye.observe($('radar'));
async function shelf() { try { const r = await fetch('api/firmware', { redirect: 'manual' }); if (r.ok) { files = await r.json(); dirty = true; } } catch { /* asked again later */ } }

function chart(name, rows, step, from, to, width) {
  const [what, id] = learned[name] ? [name] : name.split(' '), of = id ? ` ${id.slice(-4)}` : '', [f0, e0, unit, dec] = learned[name] ?? NAMES[what] ?? [name, name, '', 1], [f, e] = [f0 + of, e0 + of], box = el('div', null, 'chart'), head = el('header'), say = el('span');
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
function told({ kind, detail: d }) {
  const sim = d.source === 'sim' ? ' (sim)' : '';
  switch (kind) {
    case 'connected': return fi ? 'Laite yhdistyi palvelimeen' : 'The board connected';
    case 'disconnected': return fi ? `Laitteen yhteys katkesi (kesti ${num(d.after_s / 60)} min)` : `The board's connection ended (${num(d.after_s / 60)} min)`;
    case 'source': return (fi ? 'Lähde: ' : 'Source: ') + (d.source === 'live' ? N.sensor : d.source === 'none' ? S.none : S.sim);
    case 'sensor': return `${fi ? 'Anturi' : 'Sensor'} ${d.id.slice(-4)}: ${{ up: ['yhteys kunnossa', 'link up'], down: ['yhteys poikki, etsitään', 'link lost, searching'], 'given up': ['ei löytynyt, irrotettu', 'not found, let go'] }[d.link]?.[fi ? 0 : 1] ?? ''}`;
    case 'alarm': { const n = d.text?.[fi ? 'fi' : 'en'] || (fi ? `Hälytys ${d.id}` : `Alarm ${d.id}`), p = { active: ['alkoi', 'started'], acknowledged: ['kuitattu laitteella', 'acknowledged on the board'], latched: ['jäi näkyviin', 'latched'], ended: ['päättyi', 'ended'] }[d.phase]; return `${n}: ${p ? p[fi ? 0 : 1] : d.phase}${sim}`; }
    case 'firmware asked': return fi ? `Anturille ${d.sensor.slice(-4)} valittiin ohjelma ${d.version}` : `Program ${d.version} was chosen for sensor ${d.sensor.slice(-4)}`;
    case 'firmware': return `${fi ? 'Anturi' : 'Sensor'} ${d.sensor.slice(-4)}: ${{ changed: fi ? `ohjelma vaihtui, nyt ${d.version}` : `program changed, now ${d.version}`, 'went back': fi ? `ohjelma ${d.tried} ei toiminut, palasi versioon ${d.version}` : `program ${d.tried} did not work, back to ${d.version}`, 'not changed': fi ? `ohjelmaa ${d.tried} ei otettu käyttöön` : `program ${d.tried} was not taken` }[d.what] ?? d.what}`;
    case 'remote': return `${fi ? 'Etäkäyttö' : 'Remote use'}: ${{ pair: fi ? 'paritus' : 'pair', release: fi ? 'irrotus' : 'let go', camera: fi ? 'paritusikkuna auki' : 'pairing window', close: fi ? 'paritusikkuna kiinni' : 'close the window', show: fi ? 'näytä laite' : 'show itself', update: fi ? 'päivitys' : 'update', restart: fi ? 'uudelleenkäynnistys' : 'restart', log: fi ? 'loki' : 'log' }[d.what] ?? d.what}${d.sensor ? ` ${d.sensor.slice(-4)}` : ''}`;
    case 'around': { const h = d.hub ? (/^[0-9A-F]{6}$/.test(d.hub) ? `hub ${d.hub}` : d.hub) : N.a; return `${N.sensor} ${d.id.slice(-4)}: ${{ free: fi ? 'on vapaa' : 'is free', in_use: fi ? `on nyt käytössä, ${h}` : `is now used by ${h}`, lost: fi ? `menetti yhteyden, ${h}` : `lost its link to ${h}`, let_go: fi ? `vapautui, ${h} irrotti sen` : `is free, ${h} let it go` }[d.usage] ?? d.usage}`; }
    default: return kind;
  }
}
/// From the database, only for what is open.
let asking = 0;
async function refresh() {
  if (document.hidden) return; const me = ++asking;
  await Promise.all([...hubs.values()].map(async h => {
    const own = [h.history, ...[...sensors.values()].filter(s => s.hub === h).map(s => s.history)].filter(x => x.panel.box.open && x.charts.offsetParent), events = h.ev.box.open && h.events.offsetParent; if (!own.length && !events) return;
    let d = null; try { const r = await fetch(`api/history?board=${encodeURIComponent(h.name)}&hours=${hours}`, { redirect: 'manual' }); if (r.ok) d = await r.json(); } catch { /* said in the panel */ }
    if (me !== asking) return; for (const x of own) x.draw(d);
    if (events) { const t = el('table'); for (const e of d?.events ?? []) { const r = t.insertRow(); r.insertCell().textContent = clock(e.at, true); r.insertCell().textContent = told(e); } h.events.replaceChildren(d?.events.length ? t : el('p', d ? S.noev : S.nodb, 'empty')); }
  }));
}
const answer = await fetch('api/boards'); version = answer.headers.get('x-page');
for (const b of await answer.json()) hubs.set(b.name, new Hub(b.name, b.online));
shelf(); setInterval(() => { if (!document.hidden) shelf(); }, 60_000); requestAnimationFrame(frame); refresh(); setInterval(refresh, 10_000);
let turned; addEventListener('resize', () => { clearTimeout(turned); turned = setTimeout(refresh, 300); }); document.addEventListener('visibilitychange', () => { if (!document.hidden) refresh(); });
