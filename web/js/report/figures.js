// Figures for the reports. Every function returns { h, draw(s, w, h) }, drawn in mm on a Surface. Everything shown
// comes from the engine's payload; nothing is computed here beyond scaling for the page.
import { C } from "./doc.js";

export const minus = (s) => String(s).replace(/-/g, "−");
const ok = Number.isFinite;
/** Fixed decimals with a real minus sign; a dash when there is no number. */
export const num = (v, d = 1) => (ok(v) ? minus((Math.abs(v) < 0.5 * 10 ** -d ? 0 : v).toFixed(d)) : "–");
export const signed = (v, d = 1) => (ok(v) ? `${v > 0 && num(v, d) !== num(0, d) ? "+" : ""}${num(v, d)}` : "–");
const tidy = (v) => minus(+v.toFixed(3));

const mix = (a, b, f) => `#${[1, 3, 5].map((i) => Math.round(parseInt(a.slice(i, i + 2), 16) * (1 - f) + parseInt(b.slice(i, i + 2), 16) * f).toString(16).padStart(2, "0")).join("")}`;
/** White to orange, for amounts. */
const heatColor = (f) => mix("#fdf3ef", "#d23a0c", Math.max(0, Math.min(1, f)) ** 0.85);
/** Light gray over dark gray to orange, for the steps of one quantity. */
export const ramp = (i, n) => { const f = n < 2 ? 1 : i / (n - 1); return f < 0.6 ? mix("#c4c4c9", "#4a4a4f", f / 0.6) : mix("#4a4a4f", "#fa4616", (f - 0.6) / 0.4); };

const LIGHT = { ink: C.ink, muted: C.muted, grid: C.line, accent: C.accent, band: "#ececee", ftg: "#fde4db" };
const DARK = { ink: "#ededed", muted: "#a8a8ad", grid: "#34343a", accent: C.accent, band: "#232328", ftg: "#3a2119" };

/** Round steps that cover lo..hi. */
function ticks(lo, hi, n = 4) {
  const raw = (hi - lo) / n || 1, p = 10 ** Math.floor(Math.log10(raw)), m = raw / p, step = (m <= 1 ? 1 : m <= 2 ? 2 : m <= 2.5 ? 2.5 : m <= 5 ? 5 : 10) * p, out = [];
  for (let v = Math.ceil(lo / step - 1e-6) * step; v <= hi + step * 1e-6; v += step) out.push(Math.abs(v) < step * 1e-6 ? 0 : v);
  return out;
}
const niceMax = (v) => { const t = ticks(0, Math.max(v, 1e-6), 4), step = t[1] - t[0]; return Math.ceil(v / step - 1e-6) * step || step; };

/** Range of a spectrum, with room above it for the names of the bands. */
export const spectrumSpan = (values) => { const [lo, hi] = span(values); return [lo, hi + 0.16 * (hi - lo)]; };

/** Lowest and highest value with some air, for an axis. */
export function span(values, { zero = false, pad = 0.06 } = {}) {
  const v = values.filter(ok);
  let lo = v.length ? Math.min(...v) : 0, hi = v.length ? Math.max(...v) : 1;
  if (zero) { lo = Math.min(lo, 0); hi = Math.max(hi, 0); }
  const air = (hi - lo || 1) * pad;
  return [zero && lo === 0 ? 0 : lo - air, hi + air];
}

export function legend(s, items, x, y, { max = Infinity, size = 7.2, color = C.text } = {}) {
  const x0 = x;
  let rows = 1;
  for (const [name, stroke, kind = "line"] of items) {
    const point = kind === "dot" || kind === "ring", need = (point ? 3.4 : 5.8) + s.width(name, { size });
    if (x > x0 && x + need > x0 + max) { x = x0; y += 4; rows++; }
    if (kind === "ring") s.circle(x + 1.1, y - 0.9, 0.95, { fill: C.paper, stroke, width: 0.4 });
    else if (kind === "dot") s.circle(x + 1.1, y - 0.9, 1.1, { fill: stroke });
    else s.line(x, y - 0.9, x + 4.5, y - 0.9, { stroke, width: 0.6, ...(kind === "dash" ? { dash: [1.2, 0.8] } : {}) });
    s.text(name, x + (point ? 3.4 : 5.8), y, { size, color });
    x += need + 5;
  }
  return rows;
}

/**
 * Curves on two axes. `series`: [{ name, color, width, dash, pts: [[x, y]], band: [[x, lo, hi]], err: [[x, y, sd]], marks }].
 * `bands`: [[x0, x1, "beta" | "ftg", label]]. `rule`: a level drawn as a dashed line with its label.
 */
export function plot(series, { x, y, xLabel = "", yLabel = "", h = 52, bands = [], rule = null, tag = "", key = true, dark = false, xt = 5, yt = 4, keyRows = 1, pad = 9, xAt = null, xText = tidy } = {}) {
  const t = dark ? DARK : LIGHT, named = series.filter((q) => q.name), under = key && named.length > 1 ? 4 + 4 * keyRows : 0;
  return { h, draw: (s, w, H = h) => {
    const x0 = pad, x1 = w - 1.5, y0 = 6, y1 = H - 8.5 - under, X = (v) => x0 + ((v - x[0]) / (x[1] - x[0])) * (x1 - x0), Y = (v) => y1 - ((v - y[0]) / (y[1] - y[0])) * (y1 - y0);
    for (const [a, b, kind] of bands) s.rect(X(Math.max(a, x[0])), y0, X(Math.min(b, x[1])) - X(Math.max(a, x[0])), y1 - y0, { fill: kind === "ftg" ? t.ftg : t.band });
    for (const v of ticks(...y, yt)) {
      s.line(x0, Y(v), x1, Y(v), { stroke: t.grid, width: 0.15 });
      s.text(tidy(v), x0 - 1.4, Y(v) + 0.9, { size: 6.8, color: t.muted, align: "right" });
    }
    for (const v of xAt || ticks(...x, xt)) s.text(xText(v), X(v), y1 + 3.8, { size: 6.8, color: t.muted, align: "center" });
    if (yLabel) s.text(yLabel, x0, 3, { size: 7, color: t.muted });
    if (tag) s.text(tag, x1, 3, { size: 7.4, color: t.ink, font: "medium", align: "right" });
    if (xLabel) s.text(xLabel, x1, y1 + 7.4, { size: 7, color: t.muted, align: "right" });
    s.clip(x0, y0 - 0.6, x1 - x0 + 0.8, y1 - y0 + 1.2, () => {
      if (rule) s.line(x0, Y(rule.v), x1, Y(rule.v), { stroke: t.accent, width: 0.35, dash: [1.4, 1] });
      for (const q of series) {
        if (q.band) s.polyline([...q.band.map(([a, lo]) => [X(a), Y(lo)]), ...[...q.band].reverse().map(([a, , hi]) => [X(a), Y(hi)])], { fill: q.color, opacity: 0.16 }, true);
        for (const [a, m, sd] of q.err || []) if (sd > 0) s.line(X(a), Y(m - sd), X(a), Y(m + sd), { stroke: q.color, width: 0.25, opacity: 0.55 });
        let run = [];
        const flush = () => { if (!q.points) s.polyline(run, { stroke: q.color, width: q.width || 0.5, join: "round", ...(q.dash ? { dash: [1.4, 1] } : {}) }); run = []; };
        for (const [a, b] of q.pts || []) if (ok(b)) run.push([X(a), Y(b)]); else flush(); // a gap where there is no value
        flush();
        if (q.marks || q.points) for (const [a, b] of q.pts) if (ok(b)) s.circle(X(a), Y(b), 0.95, { fill: q.color });
      }
    });
    for (const [a, b, kind, label] of bands) if (label) s.text(label, (X(Math.max(a, x[0])) + X(Math.min(b, x[1]))) / 2, y0 + 3.4, { size: 6.8, font: "medium", color: kind === "ftg" ? (dark ? t.accent : C.link) : t.muted, align: "center" });
    if (rule?.label) s.text(rule.label, x1 - 0.6, Y(rule.v) - 1, { size: 6.8, color: dark ? t.accent : C.link, align: "right" });
    s.line(x0, y1, x1, y1, { stroke: t.ink, width: 0.25 });
    if (under) legend(s, named.map((q) => [q.name, q.color, q.dash ? "dash" : q.points ? "dot" : "line"]), x0, y1 + 12.4, { max: x1 - x0, color: dark ? t.ink : C.text });
  } };
}

/** Horizontal bars with the value printed at the end. rows: [{ label, value, color, text, strong }] */
export function bars(rows, { max, labelW = 30, rowH = 5.8, axis = "", room = 14 } = {}) {
  const top = niceMax(max ?? Math.max(...rows.map((r) => r.value).filter(ok), 1e-6));
  return { h: rows.length * rowH + 8.5, draw: (s, w) => {
    const x0 = labelW, x1 = w - room, y1 = rows.length * rowH, X = (v) => x0 + ((x1 - x0) * Math.min(v, top)) / top;
    for (const t of ticks(0, top, x1 - x0 < 40 ? 2 : 4)) {
      s.line(X(t), 0, X(t), y1, { stroke: C.line, width: 0.15 });
      s.text(tidy(t), X(t), y1 + 3.8, { size: 6.8, color: C.muted, align: "center" });
    }
    if (axis) s.text(axis, x1, y1 + 7.8, { size: 7, color: C.muted, align: "right" });
    rows.forEach((r, i) => {
      const y = i * rowH, b = Math.min(3.4, rowH * 0.58);
      s.text(r.label, x0 - 2.5, y + rowH / 2 + 1, { size: 7.4, align: "right", color: C.ink, font: r.strong ? "medium" : "sans" });
      if (r.value > 0) s.rect(x0, y + (rowH - b) / 2, Math.max(0.4, X(r.value) - x0), b, { fill: r.color || "#b9b9be" }, 0.5);
      s.text(r.text ?? num(r.value), X(Math.max(r.value || 0, 0)) + 1.6, y + rowH / 2 + 1, { size: 7.2, color: C.text });
    });
    s.line(x0, 0, x0, y1, { stroke: C.ink, width: 0.25 });
  } };
}

/** Points per row on one axis. rows: [{ label, points: [{ v, color, hollow }], text }]; key: legend items. */
export function dots(rows, { min = 0, max, axis = "", labelW = 30, rowH = 5.8, key = null, room = 12 } = {}) {
  const values = rows.flatMap((r) => r.points.map((p) => p.v)).filter(ok), top = max ?? niceMax(Math.max(...values, 1e-6));
  return { h: rows.length * rowH + (key ? 13.5 : 8.5), draw: (s, w) => {
    const x0 = labelW, x1 = w - room, y1 = rows.length * rowH, X = (v) => x0 + ((x1 - x0) * (Math.max(min, Math.min(v, top)) - min)) / (top - min);
    for (const t of ticks(min, top, 4)) {
      s.line(X(t), 0, X(t), y1, { stroke: C.line, width: 0.15 });
      s.text(tidy(t), X(t), y1 + 3.8, { size: 6.8, color: C.muted, align: "center" });
    }
    if (axis) s.text(axis, x1, y1 + 7.8, { size: 7, color: C.muted, align: "right" });
    rows.forEach((r, i) => {
      const y = (i + 0.5) * rowH;
      s.text(r.label, x0 - 2.5, y + 1, { size: 7.4, align: "right" });
      s.line(x0, y, x1, y, { stroke: C.hair, width: 0.15 });
      for (const p of r.points) if (ok(p.v)) s.circle(X(p.v), y, 1.2, p.hollow ? { fill: C.paper, stroke: p.color, width: 0.4 } : { fill: p.color });
      if (r.text) s.text(r.text, x1 + 1.8, y + 1, { size: 7.2, color: C.text });
    });
    if (key) legend(s, key, x0, y1 + 12.6, { max: w - x0 });
  } };
}

/** Table of shaded cells. `cell(row, col)` gives { value in 0..1, text }. */
export function matrix(rows, cols, cell, { labelW = 16, rowH = 5.6, title = "" } = {}) {
  const head = title ? 9.5 : 5;
  return { h: head + rows.length * rowH + 0.5, draw: (s, w) => {
    const cw = (w - labelW) / cols.length;
    if (title) s.text(title, labelW, 2.8, { size: 7.4, font: "medium" });
    cols.forEach((c, i) => s.text(c, labelW + (i + 0.5) * cw, head - 1.5, { size: 6.8, color: C.muted, align: "center" }));
    rows.forEach((r, j) => {
      const y = head + j * rowH;
      s.text(r, labelW - 2, y + rowH / 2 + 0.95, { size: 7.2, align: "right" });
      cols.forEach((c, i) => {
        const v = cell(j, i);
        s.rect(labelW + i * cw + 0.25, y + 0.25, cw - 0.5, rowH - 0.5, { fill: ok(v?.value) ? heatColor(v.value) : C.panel });
        if (v?.text) s.text(v.text, labelW + (i + 0.5) * cw, y + rowH / 2 + 0.9, { size: 6.6, color: v.value > 0.55 ? C.paper : C.ink, align: "center" });
      });
    });
  } };
}

/** Panels side by side. Each is a figure with its own `share` of the width. */
export function row(panels, gap = 6) {
  panels = panels.filter(Boolean);
  const h = Math.max(...panels.map((p) => p.h)), parts = panels.reduce((a, p) => a + (p.share || 1), 0);
  return { h, draw: (s, w) => {
    const free = w - gap * (panels.length - 1);
    let x = 0;
    for (const p of panels) {
      const pw = (free * (p.share || 1)) / parts;
      s.at(x, 0, () => p.draw(s, pw, p.h));
      x += pw + gap;
    }
  } };
}

/** Rows of panels. */
export function stack(rows, gap = 4) {
  return { h: rows.reduce((a, r) => a + r.h, 0) + gap * (rows.length - 1), draw: (s, w) => {
    let y = 0;
    for (const r of rows) { s.at(0, y, () => r.draw(s, w, r.h)); y += r.h + gap; }
  } };
}

/** Time against frequency in gray, with the stimulation amplitude above it and the bands marked. */
export function spectrogram(r, { h = 44, tag = "", share } = {}) {
  const g = r.spectrogram, nt = g.t.length, nf = g.f.length, data = new Uint8Array(4 * nt * nf);
  for (let j = 0; j < nf; j++) for (let i = 0; i < nt; i++) {
    const v = Math.max(0, Math.min(1, (g.db[j][i] - g.vmin) / (g.vmax - g.vmin || 1))), c = Math.round(255 - 232 * v);
    data.set([c, c, c + (c < 250 ? 1 : 0), 255], 4 * ((nf - 1 - j) * nt + i));
  }
  const pix = { w: nt, h: nf, data }, curve = r.amp_curve?.t?.length ? r.amp_curve : null, top = curve ? Math.max(...curve.ma) : 0;
  return { h, share, draw: (s, w) => {
    const x0 = 9, x1 = w - 1.5, y0 = top > 0 ? 13 : 5, y1 = h - 8.5, dur = r.duration_s, fMax = g.f.at(-1), X = (t) => x0 + (t / dur) * (x1 - x0), Y = (f) => y1 - (f / fMax) * (y1 - y0);
    if (tag) s.text(tag, x0, 3, { size: 7.4, font: "medium" });
    if (top > 0) {
      s.polyline(curve.t.map((t, i) => [X(Math.min(t, dur)), 11.6 - (curve.ma[i] / top) * 5.4]), { stroke: C.accent, width: 0.45, join: "round" });
      s.text(`${num(top, 1)} mA`, x1, 4.4, { size: 6.8, color: C.link, align: "right" });
    }
    s.pixels(pix, x0, y0, x1 - x0, y1 - y0);
    for (const f of r.beta_band || []) s.line(x0, Y(f), x1, Y(f), { stroke: C.paper, width: 0.3, dash: [1.4, 1] });
    if (r.ftg_center_hz < fMax) s.line(x0, Y(r.ftg_center_hz), x1, Y(r.ftg_center_hz), { stroke: C.accent, width: 0.35, dash: [1.4, 1] });
    for (const f of ticks(0, fMax, 4)) s.text(tidy(f), x0 - 1.4, Y(f) + 0.9, { size: 6.8, color: C.muted, align: "right" });
    for (const t of ticks(0, dur, 4)) s.text(tidy(t), X(t), y1 + 3.8, { size: 6.8, color: C.muted, align: "center" });
    s.text("Hz over seconds", x1, y1 + 7.4, { size: 7, color: C.muted, align: "right" });
  } };
}

/** Spectra of one graph as rows: one row per node, darker for more power. */
export function spectraMap(ser, freqs, { h = 30, tag = "" } = {}) {
  const X = ser.X, flat = X.flat().filter(ok).sort((a, b) => a - b), lo = flat[Math.floor(flat.length * 0.02)], hi = flat[Math.floor(flat.length * 0.98)], data = new Uint8Array(4 * X.length * freqs.length);
  X.forEach((line, j) => line.forEach((v, i) => {
    const c = Math.round(255 - 232 * Math.max(0, Math.min(1, (v - lo) / (hi - lo || 1))));
    data.set([c, c, c, 255], 4 * (j * freqs.length + i));
  }));
  const pix = { w: freqs.length, h: X.length, data };
  return { h, draw: (s, w) => {
    const x0 = 12, x1 = w - 1.5, y0 = 5, y1 = h - 8.5, fMax = freqs.at(-1), at = (f) => x0 + (f / fMax) * (x1 - x0), rowH = (y1 - y0) / X.length;
    s.text(tag, x0, 3, { size: 7.4, font: "medium" });
    s.pixels(pix, x0, y0, x1 - x0, y1 - y0);
    ser.node_labels.forEach((l, i) => s.text(l, x0 - 1.4, y0 + (i + 0.5) * rowH + 0.9, { size: 6.6, color: C.muted, align: "right" }));
    if (ser.ftg_center_hz) s.line(at(ser.ftg_center_hz), y0, at(ser.ftg_center_hz), y1, { stroke: C.accent, width: 0.35, dash: [1.4, 1] });
    for (const f of ticks(0, fMax, 5)) s.text(tidy(f), at(f), y1 + 3.8, { size: 6.8, color: C.muted, align: "center" });
    s.text("Hz", x1, y1 + 7.4, { size: 7, color: C.muted, align: "right" });
  } };
}

// ---- Leads ----
const levelOf = (c) => parseInt(c, 10);

/** One lead seen from the side with its contacts, the stimulating ones in orange and the sensed pair bracketed. */
export function leadArt(s, x, y, h, lead, { program = null, ohm = null, dark = false } = {}) {
  const t = dark ? DARK : LIGHT, contacts = lead.contacts.filter((c) => ok(levelOf(c))), levels = [...new Set(contacts.map(levelOf))].sort((a, b) => b - a);
  const metal = dark ? "#c9c9ce" : "#c4c4c9", body = dark ? "#2c2c31" : "#f0f0f2", W = Math.min(10, h * 0.13), step = (h - 5) / (levels.length + 0.35), ch = step * 0.62;
  const active = new Set((program?.electrodes || []).filter((e) => e.polarity === "Negative").map((e) => e.contact)), plus = new Set((program?.electrodes || []).filter((e) => e.polarity === "Positive").map((e) => e.contact));
  const on = (c) => (active.has(c) ? C.accent : plus.has(c) ? t.ink : metal), Y = (level) => y + step * 0.35 + levels.indexOf(level) * step;
  s.path([["M", x, y], ["L", x + W, y], ["L", x + W, y + h - W / 2], ["C", x + W, y + h + W * 0.16, x, y + h + W * 0.16, x, y + h - W / 2], ["Z"]], { fill: body, ...(dark ? {} : { stroke: C.faint, width: 0.2 }) });
  for (const level of levels) {
    const here = contacts.filter((c) => levelOf(c) === level), cw = W / here.length;
    here.forEach((c, i) => {
      s.rect(x + i * cw + (i ? 0.2 : 0), Y(level), cw - (i ? 0.2 : 0), ch, { fill: on(c) });
      if (here.length > 1) s.text(c.replace(/^\d+/, ""), x + (i + 0.5) * cw, Y(level) + ch / 2 + 0.9, { size: 6.8, font: "medium", color: active.has(c) ? "#171717" : "#3a3a3f", align: "center" });
    });
    s.text(String(level), x + W + 2, Y(level) + ch / 2 + 1, { size: 8, font: "medium", color: t.ink });
    if (ohm) {
      const v = here.map((c) => ohm[c]).filter(ok);
      if (v.length) s.text(`${v.map((q) => num(q / 1000, 1)).join(" / ")} kΩ`, x + W + 5.5, Y(level) + ch / 2 + 1, { size: 7, color: t.muted });
    }
  }
  const pair = String(program?.sensing_pair || "").split("-").map(levelOf);
  if (pair.length === 2 && pair.every((p) => levels.includes(p))) {
    const [a, b] = pair.map((p) => Y(p) + ch / 2), bx = x - 4;
    s.path([["M", x - 1, a], ["L", bx, a], ["L", bx, b], ["L", x - 1, b]], { stroke: t.ink, width: 0.35, join: "round" });
    s.text(program.sensing_pair, bx - 1.6, (a + b) / 2 + 1, { size: 7.4, font: "medium", color: t.ink, align: "right" });
  }
}

/** Both leads with the spectrum of the pair that each side sensed. Side by side when wide, stacked when tall. */
export function sessionHero(k) {
  const sides = k.sides.map((side) => {
    const program = k.active?.hemispheres?.[side], own = k.recordings.filter((r) => r.hemisphere === side && r.psd?.freqs?.length);
    return { side, lead: k.p.leads?.[side], program, rec: own.find((r) => r.pair === program?.sensing_pair && k.isStream(r) && r.stim_rate_hz === program.rate_hz) || own.find((r) => r.pair === program?.sensing_pair && k.isStream(r)) || own.find(k.isStream) || own[0] };
  }).filter((q) => q.lead || q.rec);
  if (!sides.length) return null;
  return { sides, draw: (s, w, h) => {
    const tall = h > w * 0.62, cw = tall ? w : w / sides.length, rh = tall ? h / sides.length : h;
    sides.forEach(({ side, lead, program, rec }, i) => s.at(tall ? 0 : i * cw, tall ? i * rh : 0, () => {
      s.text(`${side}${lead?.target ? `, ${lead.target}` : ""}`, 9, 9, { size: 9, font: "medium", color: "#ededed" });
      if (lead) leadArt(s, 17, 15, rh - 23, lead, { program, dark: true });
      const x = lead ? 38 : 8;
      if (rec) {
        const pts = rec.psd.freqs.map((f, j) => [f, rec.psd.db[j]]).filter((q) => q[0] >= 2 && q[0] <= 100);
        s.at(x, 12, () => plot([{ color: "#ededed", width: 0.6, pts }], { x: [0, 100], y: spectrumSpan(pts.map((q) => q[1])), xLabel: "Hz", yLabel: "dB", h: rh - 17, dark: true, tag: `${rec.pair}${rec.stim_rate_hz && k.isStream(rec) ? `, ${num(rec.stim_rate_hz, 0)} Hz` : ""}`, bands: [[...rec.beta_band, "beta", "Beta"], [...rec.ftg_band, "ftg", "FTG"]] }).draw(s, cw - x - 7, rh - 17));
      }
    }));
  } };
}
