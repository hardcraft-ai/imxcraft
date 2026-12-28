// SPDX-License-Identifier: Apache-2.0
// The page around hub-phone. The program that shows the page sets `window.start = { fi, kept, near, firmware, name }` first, in the page's own head: a script that a web view adds may run too late (`name`: what others see this telephone called, its model rather than its owner; `firmware`: the public key of those whose programs sensors get), gives messages
// (hub-phone's `In`) with `window.tell(text)`, gets a JSON array of `Out` through `window.order(text)`,
// and tells with `window.shown(false)` that nobody sees the page.
//
// In the background the page's own clock slows down or stops. A program that may go on there says `window.away(true)` and then
// asks `window.beat()` several times a second: that moves the hub on and answers `{ orders, alarm }`, a JSON text. No answer
// means that the hub does not run, and the program has to tell the person that no alarm comes.
const start = { fi: true, kept: '', near: -38, ...window.start }, $ = id => document.getElementById(id);
let held = null; // orders for the next beat, while away
const host = m => held ? held.push(...m) : (window.order ?? console.log)(JSON.stringify(m));
async function unpack(text) {
  const b = Uint8Array.from(atob(text), c => c.charCodeAt(0));
  return new Response(new Blob([b]).stream().pipeThrough(new DecompressionStream('gzip'))).arrayBuffer();
}
function wav(samples) {
  const b = new Uint8Array(44 + samples.length * 2), v = new DataView(b.buffer), word = (o, s) => { for (let i = 0; i < 4; i++) b[o + i] = s.charCodeAt(i); };
  word(0, 'RIFF'); v.setUint32(4, 36 + samples.length * 2, true); word(8, 'WAVE'); word(12, 'fmt '); v.setUint32(16, 16, true); v.setUint16(20, 1, true); v.setUint16(22, 1, true);
  v.setUint32(24, 48000, true); v.setUint32(28, 96000, true); v.setUint16(32, 2, true); v.setUint16(34, 16, true); word(36, 'data'); v.setUint32(40, samples.length * 2, true);
  samples.forEach((s, i) => v.setInt16(44 + i * 2, s * 32767, true));
  let t = ''; for (let i = 0; i < b.length; i += 8192) t += String.fromCharCode(...b.subarray(i, i + 8192));
  return btoa(t);
}
let phone, fixed, eye = 0, wanted = false, seen = true; // eye: which camera request is the latest
let torch = null; // the camera's track, if it has a lamp
const small = document.createElement('canvas');
async function camera(on) {
  wanted = on;
  const mine = ++eye, v = $('eye');
  v.srcObject?.getTracks().forEach(t => t.stop()); v.srcObject = null; torch = null; // the lamp goes out with its track
  if (!on || !seen || document.hidden) return;
  try {
    const s = await navigator.mediaDevices.getUserMedia({ audio: false, video: { facingMode: 'environment', width: { ideal: 1280 }, height: { ideal: 960 } } });
    if (mine !== eye) return s.getTracks().forEach(t => t.stop());
    v.srcObject = s; await v.play();
    const t = s.getVideoTracks()[0]; torch = t?.getCapabilities?.().torch ? t : null;
    phone.tell(JSON.stringify({ t: 'torch', there: !!torch }));
  } catch (e) { if (mine === eye) { console.log('camera', String(e)); phone.tell('{"t":"camera_failed"}'); } return; }
  const w = small.width = fixed.look_width, h = small.height = fixed.look_height, c = small.getContext('2d', { willReadFrequently: true });
  const see = () => {
    if (mine !== eye) return;
    const W = v.videoWidth, H = v.videoHeight;
    if (W && H) { const k = Math.min(W / w, H / h); c.drawImage(v, (W - w * k) / 2, (H - h * k) / 2, w * k, h * k, 0, 0, w, h); phone.look(c.getImageData(0, 0, w, h).data); }
    setTimeout(see, 66);
  };
  see();
}
// the program tells when the page is out of sight: no camera then, and the same picture again when it is back
window.shown = on => { if (on !== seen) { seen = on; if (wanted) camera(true); } };
// a program in the background may not get its word through in time; the browser itself tells this
document.addEventListener('visibilitychange', () => { if (wanted) camera(true); });
window.away = on => { const h = held ?? []; held = on ? h : null; if (!on && h.length) host(h); };
window.beat = () => { if (!phone) return ''; phone.tick(performance.now()); obey(); return JSON.stringify({ orders: held?.splice(0) ?? [], alarm: phone.alarm() }); };
const sounds = {};
function obey() {
  const all = phone.orders(); if (all === '[]') return;
  const pass = [];
  for (const o of JSON.parse(all)) {
    if (o.t === 'camera') camera(o.on);
    else if (o.t === 'torch') torch?.applyConstraints({ advanced: [{ torch: o.on }] }).catch(e => console.log('torch', String(e)));
    else pass.push(o.t === 'sound' ? { ...o, wav: sounds[o.priority] ??= wav(fixed.sound(o.priority)) } : o);
  }
  if (pass.length) host(pass);
}
const { init, Phone } = (() => { /*GLUE*/ })();
try {
  const m = await init({ module_or_path: await unpack(/*WASM*/'') }), ctx = $('screen').getContext('2d', { alpha: false });
  fixed = { look_width: Phone.look_width(), look_height: Phone.look_height(), sound: p => Phone.sound(p, 0.9) };
  phone = new Phone(start.fi, start.kept, start.near);
  if (start.name) phone.name(start.name);
  if (start.remote) phone.remote(true);
  if (start.firmware) phone.firmware_key(start.firmware);
  window.tell = t => phone.tell(t);
  const at = e => { const r = $('screen').getBoundingClientRect(); return [(e.clientX - r.left) / r.width * 480, (e.clientY - r.top) / r.height * 800]; };
  let finger = null;
  $('screen').addEventListener('pointerdown', e => { if (finger === null) { finger = e.pointerId; phone.touch(0, ...at(e)); } });
  $('screen').addEventListener('pointermove', e => { if (e.pointerId === finger) phone.touch(1, ...at(e)); });
  for (const n of ['pointerup', 'pointercancel']) window.addEventListener(n, e => { if (e.pointerId === finger) { finger = null; phone.touch(2, ...(n === 'pointerup' ? at(e) : [-10, -10])); } });
  setInterval(() => { phone.tick(performance.now()); obey(); }, 30);
  // the alarm lamp as a strip of light along the top edge, as on a board that has one
  let lamp = '';
  const draw = () => {
    const d = new Date(); phone.frame(d.getHours(), d.getMinutes());
    const l = phone.lamp(); if (l !== lamp) $('lamp').className = lamp = l;
    ctx.putImageData(new ImageData(new Uint8ClampedArray(m.memory.buffer, phone.pixels(), 480 * 800 * 4), 480, 800), 0, 0);
    requestAnimationFrame(draw);
  };
  phone.tick(performance.now()); draw(); host([{ t: 'ready' }]);
} catch (e) { $('word').textContent = (start.fi ? 'Hubi ei käynnisty: ' : 'The hub does not start: ') + e; host([{ t: 'failed', why: String(e) }]); }
