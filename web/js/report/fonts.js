// Fonts for the reports, read from this site. The TrueType files are parsed here, so text is measured the same way for
// the preview, SVG files, images and PDF, and every file carries only the letters it uses.
const at = (name) => new URL(`../../fonts/report/${name}.ttf`, import.meta.url).href;
const SOURCES = {
  sans: { url: at("IBMPlexSans-Regular"), family: "IBM Plex Sans", weight: 400, ps: "IBMPlexSans" },
  medium: { url: at("IBMPlexSans-Medium"), family: "IBM Plex Sans", weight: 500, ps: "IBMPlexSans-Medium" },
  bold: { url: at("IBMPlexSans-SemiBold"), family: "IBM Plex Sans", weight: 600, ps: "IBMPlexSans-SemiBold" },
  mono: { url: at("IBMPlexMono-Regular"), family: "IBM Plex Mono", weight: 400, ps: "IBMPlexMono" },
};

export const PT = 25.4 / 72; // mm per point

export const b64 = (bytes) => {
  let s = "";
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
};

class TTF {
  constructor(bytes) {
    this.bytes = bytes;
    const dv = (this.dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength)), T = (this.tables = {});
    for (let i = 0; i < dv.getUint16(4); i++) {
      const o = 12 + 16 * i;
      T[String.fromCharCode(...bytes.subarray(o, o + 4))] = { off: dv.getUint32(o + 8), len: dv.getUint32(o + 12) };
    }
    if (!T.glyf || !T.cmap) throw new Error("Not a TrueType font");
    this.upm = dv.getUint16(T.head.off + 18);
    this.box = [36, 38, 40, 42].map((o) => dv.getInt16(T.head.off + o));
    this.longLoca = dv.getInt16(T.head.off + 50) === 1;
    this.ascent = dv.getInt16(T.hhea.off + 4);
    this.descent = dv.getInt16(T.hhea.off + 6);
    this.numGlyphs = dv.getUint16(T.maxp.off + 4);
    this.numH = dv.getUint16(T.hhea.off + 34);
    this.map = new Map();
    this.readCmap();
  }

  readCmap() {
    const { dv } = this, base = this.tables.cmap.off;
    let pick = 0, rank = -1;
    for (let i = 0; i < dv.getUint16(base + 2); i++) {
      const off = base + dv.getUint32(base + 8 + 8 * i), format = dv.getUint16(off), r = format === 12 ? 2 : format === 4 ? 1 : -1;
      if (r > rank) { rank = r; pick = off; }
    }
    if (rank === 2) {
      for (let i = 0; i < dv.getUint32(pick + 12); i++) {
        const o = pick + 16 + 12 * i, s = dv.getUint32(o), e = dv.getUint32(o + 4), g = dv.getUint32(o + 8);
        for (let c = s; c <= e; c++) this.map.set(c, g + c - s);
      }
    } else if (rank === 1) {
      const n = dv.getUint16(pick + 6) / 2, end = pick + 14, start = end + 2 * n + 2, delta = start + 2 * n, range = delta + 2 * n;
      for (let i = 0; i < n; i++) {
        const s = dv.getUint16(start + 2 * i), e = dv.getUint16(end + 2 * i), d = dv.getUint16(delta + 2 * i), ro = dv.getUint16(range + 2 * i);
        for (let c = s; c <= e && c !== 0xffff; c++) {
          let g = ro ? dv.getUint16(range + 2 * i + ro + 2 * (c - s)) : c;
          if (g || !ro) g = (g + d) & 0xffff;
          if (g) this.map.set(c, g);
        }
      }
    }
  }

  gid(ch) { return this.map.get(ch.codePointAt(0)) || 0; }

  advance(gid) { return this.dv.getUint16(this.tables.hmtx.off + 4 * Math.min(gid, this.numH - 1)); }

  glyphRange(gid) {
    const o = this.tables.loca.off;
    return this.longLoca ? [this.dv.getUint32(o + 4 * gid), this.dv.getUint32(o + 4 * gid + 4)] : [2 * this.dv.getUint16(o + 2 * gid), 2 * this.dv.getUint16(o + 2 * gid + 2)];
  }

  /** The same font with every glyph outside `chars` left empty and the layout tables dropped. Glyph numbers stay. */
  subset(chars) {
    const { dv, bytes, tables: T } = this, keep = new Set([0]), queue = [0];
    const add = (g) => { if (!keep.has(g)) { keep.add(g); queue.push(g); } };
    for (const ch of chars) add(this.gid(ch));
    while (queue.length) { // parts of composite glyphs
      const [a, b] = this.glyphRange(queue.pop());
      let o = T.glyf.off + a;
      if (b <= a || dv.getInt16(o) >= 0) continue;
      o += 10;
      for (let flags = 0x20; flags & 0x20;) {
        flags = dv.getUint16(o);
        add(dv.getUint16(o + 2));
        o += 4 + (flags & 1 ? 4 : 2) + (flags & 8 ? 2 : flags & 0x40 ? 4 : flags & 0x80 ? 8 : 0);
      }
    }
    const loca = new DataView(new ArrayBuffer(4 * (this.numGlyphs + 1))), chunks = [];
    let size = 0;
    for (let g = 0; g < this.numGlyphs; g++) {
      loca.setUint32(4 * g, size);
      if (!keep.has(g)) continue;
      const [a, b] = this.glyphRange(g);
      chunks.push([size, bytes.subarray(T.glyf.off + a, T.glyf.off + b)]);
      size += (b - a + 3) & ~3;
    }
    loca.setUint32(4 * this.numGlyphs, size);
    const glyf = new Uint8Array(Math.max(size, 4));
    chunks.forEach(([o, c]) => glyf.set(c, o));
    const part = (t) => bytes.slice(T[t].off, T[t].off + T[t].len), head = part("head"), post = new Uint8Array(32);
    new DataView(head.buffer).setInt16(50, 1);
    new DataView(post.buffer).setUint32(0, 0x00030000);
    const out = { cmap: part("cmap"), glyf, head, hhea: part("hhea"), hmtx: part("hmtx"), loca: new Uint8Array(loca.buffer), maxp: part("maxp"), post };
    for (const t of ["OS/2", "name", "cvt ", "fpgm", "prep"]) if (T[t]) out[t] = part(t);
    const names = Object.keys(out).sort(), n = names.length, pad = (v) => (v + 3) & ~3;
    let off = 12 + 16 * n;
    const file = new Uint8Array(off + names.reduce((s, t) => s + pad(out[t].length), 0)), fv = new DataView(file.buffer), p = 2 ** Math.floor(Math.log2(n));
    fv.setUint32(0, 0x00010000);
    [n, p * 16, Math.log2(p), (n - p) * 16].forEach((v, i) => fv.setUint16(4 + 2 * i, v));
    names.forEach((t, i) => {
      file.set(out[t], off);
      let sum = 0;
      for (let k = 0; k < out[t].length; k += 4) sum = (sum + fv.getUint32(off + k)) >>> 0;
      for (let k = 0; k < 4; k++) file[12 + 16 * i + k] = t.charCodeAt(k);
      [sum, off, out[t].length].forEach((v, k) => fv.setUint32(16 + 16 * i + 4 * k, v));
      off += pad(out[t].length);
    });
    return file;
  }
}

// Plain spellings for characters that a font does not have
const PLAIN = { "β": "beta", "θ": "theta", "κ": "kappa", "σ": "sigma", "ξ": "xi", "λ": "lambda", "Δ": "d", "Ω": "Ohm", "μ": "µ", "−": "-", "–": "-", "\u00a0": " " };

let loading = null;

/** Loads the fonts once. Rejects when they cannot be read; the next call tries again. */
export function loadReportFonts() {
  loading ||= (async () => {
    const faces = {};
    await Promise.all(Object.entries(SOURCES).map(async ([key, src]) => {
      const resp = await fetch(src.url);
      if (!resp.ok) throw new Error("The report fonts could not be read.");
      const bytes = new Uint8Array(await resp.arrayBuffer()), screen = `FixelReport-${key}`;
      document.fonts.add(await new FontFace(screen, bytes).load());
      faces[key] = { ...src, key, screen, bytes, ttf: new TTF(bytes) };
    }));
    return {
      faces,
      clean: (key, str) => [...str].map((c) => (faces[key].ttf.map.has(c.codePointAt(0)) ? c : PLAIN[c] ?? "?")).join(""),
      /** Width in mm at `size` points. */
      width(key, str, size) {
        const { ttf } = faces[key];
        let w = 0;
        for (const ch of str) w += ttf.advance(ttf.gid(ch));
        return (w / ttf.upm) * size * PT;
      },
      /** @font-face rules with only the characters in `used` (key -> Set of characters). */
      embed: (used) => Object.entries(used).map(([k, set]) =>
        `@font-face{font-family:"${faces[k].family}";font-weight:${faces[k].weight};src:url(data:font/ttf;base64,${b64(faces[k].ttf.subset(set))}) format("truetype")}`).join(""),
    };
  })().catch((err) => { loading = null; throw err; });
  return loading;
}
