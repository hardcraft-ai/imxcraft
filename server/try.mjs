// SPDX-License-Identifier: Apache-2.0
// The page and the server without any hardware: hub-server itself, and hubs made up here, with a sensor that wanders between them.
//   node server/try.mjs HUB-SERVER WEB [PORT]      then open http://localhost:PORT
// A script may use it as a bench for CI: what a hub does to a request, and any trouble worth seeing, is a few lines below.
import { spawn } from 'node:child_process'; import { createHash } from 'node:crypto'; import http from 'node:http'; import net from 'node:net'; import fs from 'node:fs'; import os from 'node:os'; import path from 'node:path';
const [program, web, port = 8090] = process.argv.slice(2), inner = +port + 1, dir = fs.mkdtempSync(path.join(os.tmpdir(), 'hub-try-'));
// as it is now, without the packed files of an earlier build
const own_web = path.join(dir, 'web'); fs.mkdirSync(own_web); for (const f of fs.readdirSync(web)) if (!f.endsWith('.gz')) fs.copyFileSync(path.join(web, f), path.join(own_web, f));
const HUBS = [{ name: 'HUB-1', id: '0A1B2C', at: [0, 0] }, { name: 'HUB-2', id: '0D1E2F', at: [4, 0] }, { name: 'PHONE', id: '0F2A3B', at: [1.5, 2.5], phone: true }, { name: 'HUB-4', off: true }];
fs.writeFileSync(path.join(dir, 'devices'), HUBS.map(h => `${h.name} ${createHash('sha256').update('t-' + h.name).digest('hex')}\n`).join(''));
fs.mkdirSync(path.join(dir, 'firmware/pico-w-sensor'), { recursive: true }); for (const [v, fi, en] of [['2.0', 'Valoisuus', 'Light'], ['2.1', 'Valoisuus ja sirun lämpötila', "Light and the chip's temperature"]]) { fs.writeFileSync(path.join(dir, `firmware/pico-w-sensor/${v}.imxfw`), 'x'); fs.writeFileSync(path.join(dir, `firmware/pico-w-sensor/${v}.json`), JSON.stringify({ fi, en })); }
const server = spawn(program, { stdio: 'inherit', env: { BIND: `127.0.0.1:${inner}`, DEVICES: path.join(dir, 'devices'), WEB: own_web, FRONT: '127.0.0.1', FIRMWARE: path.join(dir, 'firmware') } });
const end = () => { server.kill(); fs.rmSync(dir, { recursive: true, force: true }); process.exit(); }; process.on('SIGINT', end); process.on('SIGTERM', end);
// in place of the web server in front, which knows who is signed in
const front = http.createServer((q, r) => { const p = http.request({ port: inner, host: '127.0.0.1', method: q.method, path: q.url, headers: { ...q.headers, 'x-authentik-username': 'try' } }, a => { r.writeHead(a.statusCode, a.headers); a.pipe(r); }); p.on('error', () => r.destroy()); q.pipe(p); });
front.on('upgrade', (q, s) => { const c = net.connect(inner, '127.0.0.1', () => { c.write(`${q.method} ${q.url} HTTP/1.1\r\n${Object.entries({ ...q.headers, 'x-authentik-username': 'try' }).map(([k, v]) => `${k}: ${v}\r\n`).join('')}\r\n`); s.pipe(c).pipe(s); }); c.on('error', () => s.destroy()); s.on('error', () => c.destroy()); });
front.listen(+port, () => console.log(`http://localhost:${port}`));

const start = Date.now(), T = () => (Date.now() - start) / 1000;
const SENSORS = [{ id: 'C01122334455', at: t => [2 + 1.8 * Math.sin(t / 9), .6 + .5 * Math.cos(t / 7)], hub: 'HUB-1', since: 0, version: '2.1' }, { id: 'D0AABBCCDDA1', at: () => [3.2, 1.4], hub: null, since: 0, version: '2.0' }];
const dbm = (a, b) => Math.round(-59 - 20 * Math.log10(Math.max(.05, Math.hypot(a[0] - b[0], a[1] - b[1]))) + 2 * (Math.random() - .5));
const own = h => SENSORS.filter(s => s.hub === h.name), secs = s => Math.round(T() - s.since);
// the second hub's battery runs down from 24 % in a minute and is then charged; the telephone's is low
function battery(h) {
  const s = T() % 90, p = h === HUBS[1] ? s < 60 ? 24 - Math.floor(s / 2.6) : 5 + Math.floor((s - 60) / 2) : h.phone ? 15 : 41, charging = h === HUBS[0] || h === HUBS[1] && s >= 60;
  return { percent: p, charging, minutes_full: charging ? 127 : null, minutes_left: charging ? null : p * 9 };
}
function state(h) {
  const t = T(), at = p => dbm(h.at, p), word = d => d >= -40 ? 'here' : d >= -62 ? 'near' : d >= -78 ? 'room' : 'far', mine = own(h);
  const around = [...SENSORS.map(s => { const d = at(s.at(t)), o = HUBS.find(x => x.name === s.hub); return { sensor: true, id: s.id, name: '', dbm: d, distance: word(d), heard_s: 0, mine: s.hub === h.name, usage: o ? 'in_use' : 'free', hub: o?.id, hub_name: o?.name, hub_dbm: o ? dbm(o.at, s.at(t)) : null, since_s: secs(s) }; }),
    ...HUBS.filter(o => o !== h && !o.off).map(o => { const d = at(o.at); return { sensor: false, id: o.id, name: o.name, dbm: d, distance: word(d), heard_s: 0, sensors: own(o).length, battery: 70 }; })];
  const label = { fi: 'Valoisuus', en: 'Light' }, lux = 200 + 60 * Math.sin(t / 3), sim = !mine.length;
  // the second hub's alarm lamp goes through what a lamp can show, eight seconds each
  const lamp = h === HUBS[1] ? Math.floor(t / 8) % 4 : 0;
  return { t: 'state', now_ms: Date.now() - start + 1000, mono_ms: 0, source: sim ? 'sim' : 'live', source_version: 'try', hub_version: '0', scenario: sim ? 'stable' : null, link: true, sweep: { fi: '6 s', en: '6 s' }, traces: [{ kind: 'light', label }],
    values: [{ name: 'LUX', unit: 'lx', show: 'lx', mdc: null, label, decimals: 0, place: 'main', tint: 0xf0c060, status: 'valid', value: lux, age_ms: null, low: null, high: null }], alerts: [], sound: null, lamp: [null, 'low', 'medium', 'high'][lamp], lamp_flashing: lamp > 1, audio_pause_left_s: null,
    battery: battery(h), wifi: { connected: true, dbm: -58 }, sensors: mine.map((s, i) => ({ id: s.id, dbm: at(s.at(t)), sent: 1000, lost: 3, link: true, given_up: false, gives: i ? [] : ['LUX', '~light'] })), around, remote: h.phone ? ['pair', 'release', 'show'] : ['pair', 'release', 'camera', 'close', 'show', 'update', 'restart', 'log'] };
}
for (let i = 0; i < 50; i++) try { await fetch(`http://127.0.0.1:${inner}/healthz`); break; } catch { await new Promise(r => setTimeout(r, 100)); }
for (const h of HUBS.filter(h => !h.off)) (function connect() {
  const ws = new WebSocket(`ws://127.0.0.1:${inner}/ingest`, { headers: { authorization: 'Bearer t-' + h.name } }); let seq = 0, timers = [];
  const say = m => ws.readyState === 1 && ws.send(JSON.stringify(m)), is = s => ({ t: 'firmware_is', sensor: s.id, target: 'pico-w-sensor', version: s.version, phase: 'runs' });
  ws.onopen = () => { say(state(h)); own(h).forEach(s => say(is(s))); timers = [setInterval(() => say(state(h)), 250), setInterval(() => { if (own(h).length) say({ t: 'wave', kind: 'light', start_ms: Date.now() - start + 900, period_us: 20000, seq: seq++, samples: Array.from({ length: 5 }, (_, i) => Math.round(500 + 380 * Math.sin((Date.now() + i * 20) / 260))) }); }, 100)]; };
  ws.onmessage = ({ data }) => {
    const m = JSON.parse(data), tell = (phase, ms = 0) => setTimeout(() => say({ t: 'remote_is', id: m.id, phase }), ms), s = SENSORS.find(s => s.id === m.sensor);
    if (m.t === 'firmware_set' && s) { say({ ...is(s), phase: 'sending', next: m.version, percent: 40 }); setTimeout(() => { s.version = m.version; say(is(s)); }, 2000); }
    if (m.t !== 'remote_do') return;
    if (m.what === 'pair') { tell('connecting', 100); setTimeout(() => { s.hub = h.name; s.since = T(); say(is(s)); tell('done'); }, 900); }
    else if (m.what === 'release') { say({ ...is(s), phase: 'gone' }); s.hub = null; s.since = T(); tell('done', 100); }
    else if (m.what === 'log') { for (let i = 0; i < 60; i++) say({ t: 'remote_log', id: m.id, line: `2026-01-01T00:00:${String(i).padStart(2, '0')} ${h.name} line ${i}` }); tell('done', 100); }
    else tell('done', 100);
  };
  ws.onclose = () => { timers.forEach(clearInterval); setTimeout(connect, 500); }; ws.onerror = () => {};
})();
