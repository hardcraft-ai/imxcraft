// SPDX-License-Identifier: Apache-2.0
// Who is near whom, from the strength of the advertisements. One hub is in the middle. How far the others are from it is what it
// hears, on a scale where each ring is several times farther than the one inside it. The direction is not known: where other
// hubs hear the same sensors too, the marks turn until those distances fit as well.
const FI = !new URLSearchParams(location.search).has('en'), NS = 'http://www.w3.org/2000/svg';
const W = FI ? { rings: ['vieressä', 'lähellä', 'samassa tilassa', 'kaukana'], sensor: 'Anturi', closer: 'lähestyy', away: 'loittonee', silent: s => `ei kuulu, ${s} s`, about: 'noin', over: 'yli', hub: 'hubi', label: n => `Etäisyydet hubista ${n}` }
: { rings: ['right here', 'near', 'in the same room', 'far'], sensor: 'Sensor', closer: 'coming closer', away: 'going away', silent: s => `silent for ${s} s`, about: 'about', over: 'over', hub: 'hub', label: n => `Distances from hub ${n}` };
const MIN = -34, MAX = -96, EDGES = [-40, -62, -78], C = 360, R = 318, IN = 46;
/// Metres in the open, with the transmitters used here: 0 dB of luck gives half or twice as much indoors.
export const metres = dbm => 10 ** ((-59 - dbm) / 20);
const radius = dbm => IN + Math.max(0, Math.min(1, (MIN - dbm) / (MIN - MAX))) * (R - IN);
const STEPS = [.1, .2, .3, .5, .7, 1, 1.5, 2, 3, 4, 5, 7, 10, 15, 20, 30];
export const said = dbm => { const m = metres(dbm); if (m > 32) return `${W.over} 30 m`; const s = STEPS.reduce((a, b) => Math.abs(Math.log(b / m)) < Math.abs(Math.log(a / m)) ? b : a); return `${W.about} ${s.toLocaleString(FI ? 'fi-FI' : 'en-GB')} m`; };
const make = (tag, a = {}, parent) => { const e = document.createElementNS(NS, tag); for (const k in a) e.setAttribute(k, a[k]); parent?.append(e); return e; };
/// A hub whose battery runs low has another colour here too.
const paint = (mark, power) => mark.setAttribute('fill', power === 'drained' ? 'var(--bad)' : power === 'low' ? 'var(--low)' : 'var(--hub)');
const calm = matchMedia('(prefers-reduced-motion: reduce)');

export class Radar {
  constructor(svg, list) {
    this.svg = svg; this.list = list; this.marks = new Map(); this.center = null;
    const rings = make('g', { class: 'ring' }, svg);
    [...EDGES, MAX].map(radius).reverse().forEach((r, i) => make('circle', { cx: C, cy: C, r, fill: 'var(--mark)', 'fill-opacity': .035 + i * .02, stroke: 'var(--line)' }, rings));
    [MIN, ...EDGES].forEach((from, i) => { const t = make('text', { x: C, y: C - (radius(EDGES[i] ?? MAX) - 17), 'text-anchor': 'middle' }, rings); t.textContent = i < 3 ? `${W.rings[i]}, ${said(EDGES[i]).replace(W.about + ' ', '')}` : W.rings[3]; });
    this.waves = make('g', {}, svg); this.lines = make('g', {}, svg); this.trails = make('g', {}, svg); this.tops = make('g', {}, svg);
    const m = this.middle = make('g', {}, svg); make('rect', { x: C - 17, y: C - 17, width: 34, height: 34, rx: 9, fill: 'var(--hub)' }, m); this.name = make('text', { x: C, y: C + 36, 'text-anchor': 'middle' }, m);
  }
  /// `hears`: {hub: [{id, name, sensor, dbm, heard, owner, usage}]} by the hubs' names; `power`: '', 'low' or 'drained'.
  tell(center, hears, power, percent) {
    if (center !== this.center) { this.center = center; for (const m of this.marks.values()) m.g.remove(), m.trail.remove(), m.line.remove(); this.marks.clear(); }
    this.name.textContent = center + (power ? ` ${percent} %` : ''); paint(this.middle.firstChild, power); this.svg.setAttribute('aria-label', W.label(center));
    this.hears = hears; const now = performance.now(), here = hears[center] ?? [], there = new Set();
    for (const x of here) {
      const key = x.sensor ? x.id : x.name; there.add(key);
      let m = this.marks.get(key);
      if (!m) {
        let h = 0; for (const c of key) h = (h * 31 + c.charCodeAt(0)) % 3600; // the same one starts from the same side
        const g = make('g', {}, this.tops); m = { a: h * Math.PI / 1800, r: radius(x.dbm), old: [], g, line: make('line', { x1: C, y1: C }, this.lines), trail: make('path', { fill: 'none', stroke: x.sensor ? 'var(--mark)' : 'var(--hub)', 'stroke-width': 3, 'stroke-linecap': 'round', opacity: .35 }, this.trails) };
        m.band = make('line', { stroke: x.sensor ? 'var(--mark)' : 'var(--hub)', 'stroke-width': 12, 'stroke-linecap': 'round', opacity: .16 }, this.lines);
        if (x.sensor) make('circle', { r: 11, fill: 'var(--mark)' }, g); else make('rect', { x: -13, y: -13, width: 26, height: 26, rx: 7, fill: 'var(--hub)' }, g);
        m.text = make('text', { y: 30, 'text-anchor': 'middle' }, g); this.marks.set(key, m);
      }
      m.x = x; m.to = radius(x.dbm); m.text.textContent = x.sensor ? `${W.sensor} ${x.id.slice(-4)}` : x.name + (x.power ? ` ${x.percent} %` : ''); if (!x.sensor) paint(m.g.firstChild, x.power);
      if (!m.old.length || now - m.old.at(-1)[0] > 900) { m.old.push([now, x.dbm]); while (m.old.length > 40) m.old.shift(); }
      if (x.heard === 0 && now - (m.pulse ?? 0) > 1900 && !calm.matches) { m.pulse = now; const c = make('circle', { fill: 'none', stroke: x.sensor ? 'var(--mark)' : 'var(--hub)', 'stroke-width': 2 }, this.waves); this.rise(c, m, now); }
    }
    for (const [k, m] of this.marks) if (!there.has(k)) { m.g.remove(); m.trail.remove(); m.line.remove(); m.band.remove(); this.marks.delete(k); }
    this.rows(here);
  }
  rise(c, m, from) { const step = now => { const p = (now - from) / 1500; if (p >= 1 || !m.g.isConnected) return c.remove(); const [x, y] = this.at(m); c.setAttribute('cx', x); c.setAttribute('cy', y); c.setAttribute('r', 11 + p * 42); c.setAttribute('opacity', .6 * (1 - p)); requestAnimationFrame(step); }; requestAnimationFrame(step); }
  at(m, r = m.r) { return [C + r * Math.sin(m.a), C - r * Math.cos(m.a)]; }
  /// What a third one hears of both: the angle between them follows from the three distances.
  turn() {
    const all = [...this.marks.entries()];
    for (const [k, m] of all) for (const [l, o] of all) if (k < l) {
      const d = this.between(k, m, l, o); let gap = Math.atan2(Math.sin(o.a - m.a), Math.cos(o.a - m.a)), want = null;
      if (d != null) { const cos = (m.r ** 2 + o.r ** 2 - d ** 2) / (2 * m.r * o.r); want = Math.acos(Math.max(-1, Math.min(1, cos))); }
      const least = .42; if (want == null || want < least) want = Math.abs(gap) < least ? least : want == null ? null : least; // names must not lie on each other
      if (want != null) { const by = (want - Math.abs(gap)) * .02 * (gap < 0 ? -1 : 1); m.a -= by; o.a += by; }
    }
  }
  between(k, m, l, o) {
    const heard = [this.hears[k]?.find(x => (x.sensor ? x.id : x.name) === l), this.hears[l]?.find(x => (x.sensor ? x.id : x.name) === k)].filter(x => x && x.heard < 15);
    return heard.length ? radius(heard.reduce((s, x) => s + x.dbm, 0) / heard.length) : null;
  }
  draw() {
    this.turn();
    for (const m of this.marks.values()) {
      m.r += (m.to - m.r) * (calm.matches ? 1 : .06);
      const [x, y] = this.at(m), quiet = m.x.heard >= 15, mine = m.x.owner === this.center, lost = m.x.usage === 'lost';
      m.g.setAttribute('transform', `translate(${x.toFixed(1)} ${y.toFixed(1)})`); m.g.setAttribute('opacity', quiet ? .35 : 1);
      m.line.setAttribute('x2', x); m.line.setAttribute('y2', y); m.line.setAttribute('stroke', lost ? 'var(--bad)' : 'var(--mark)'); m.line.setAttribute('stroke-width', mine ? 3 : 0); if (lost) m.line.setAttribute('stroke-dasharray', '6 7'); else m.line.removeAttribute('stroke-dasharray');
      const [[x1, y1], [x2, y2]] = [this.at(m, radius(m.x.dbm + 6)), this.at(m, radius(m.x.dbm - 6))]; for (const [n, v] of [['x1', x1], ['y1', y1], ['x2', x2], ['y2', y2]]) m.band.setAttribute(n, v);
      // the way it has come: the distances of the last moments, a little aside so that they do not lie on each other
      const n = m.old.length; m.trail.setAttribute('d', n < 3 ? '' : 'M' + m.old.map((o, i) => { const r = radius(o[1]), a = m.a - (n - 1 - i) * .011; return `${(C + r * Math.sin(a)).toFixed(1)} ${(C - r * Math.cos(a)).toFixed(1)}`; }).join('L'));
    }
  }
  rows(here) {
    const now = performance.now();
    this.list.replaceChildren(...[...here].sort((a, b) => b.dbm - a.dbm).map(x => {
      const m = this.marks.get(x.sensor ? x.id : x.name), was = m?.old.findLast(o => now - o[0] > 4000)?.[1], by = was == null ? 0 : x.dbm - was, quiet = x.heard >= 15;
      const row = document.createElement('div'), add = (tag, text, cls) => { const e = document.createElement(tag); if (text) e.textContent = text; if (cls) e.className = cls; row.append(e); return e; };
      row.className = quiet ? 'row silent' : 'row'; add('b', x.sensor ? `${W.sensor} ${x.id.slice(-4)}` : x.name); add('span', quiet ? W.silent(x.heard) : said(x.dbm), 'far');
      add('i').style.setProperty('--to', `${Math.round(100 * (radius(x.dbm) - IN) / (R - IN))}%`);
      add('small', `${x.dbm.toLocaleString(FI ? 'fi-FI' : 'en-GB').replace('-', '−')} dBm, ${W.rings[EDGES.findIndex(e => x.dbm >= e) < 0 ? 3 : EDGES.findIndex(e => x.dbm >= e)]}${quiet || Math.abs(by) < 5 ? '' : `, ${by > 0 ? W.closer : W.away}`}${x.note ? `. ${x.note}` : ''}`);
      return row;
    }));
  }
}
