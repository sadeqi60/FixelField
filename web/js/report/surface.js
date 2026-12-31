// A drawing in millimeters that can be shown as SVG, turned into pixels or written to a PDF. Reports and figures are
// drawn once on a Surface and every writer replays the same list, so all formats match. This is the drawing model of
// the FixelLead reports.
import { BRAND } from "../brand.js";
import { PT } from "./fonts.js";

const rad = (d) => (d * Math.PI) / 180;

/** Cubic segments for a circular arc from a0 to a1 degrees (y points down), starting from the current point. */
export function arcTo(cx, cy, r, a0, a1) {
  const n = Math.max(1, Math.ceil(Math.abs(a1 - a0) / 60)), step = rad((a1 - a0) / n), k = (4 / 3) * Math.tan(step / 4) * r, out = [];
  for (let i = 0; i < n; i++) {
    const s = rad(a0) + i * step, e = s + step;
    out.push(["C",
      cx + r * Math.cos(s) - k * Math.sin(s), cy + r * Math.sin(s) + k * Math.cos(s),
      cx + r * Math.cos(e) + k * Math.sin(e), cy + r * Math.sin(e) - k * Math.cos(e),
      cx + r * Math.cos(e), cy + r * Math.sin(e)]);
  }
  return out;
}

const move = (cmds, k, x, y) => cmds.map(([op, ...p]) => [op, ...p.map((v, i) => v * k + (i % 2 ? y : x))]);

export class Surface {
  constructor(fonts, w, h) {
    Object.assign(this, { fonts, w, h, ops: [], ox: 0, oy: 0 });
  }

  /** Runs `fn` with the origin moved to (x, y). */
  at(x, y, fn) {
    const [px, py] = [this.ox, this.oy];
    this.ox += x;
    this.oy += y;
    fn(this);
    this.ox = px;
    this.oy = py;
    return this;
  }

  path(cmds, style) {
    this.ops.push({ t: "path", cmds: move(cmds, 1, this.ox, this.oy), ...style });
    return this;
  }

  rect(x, y, w, h, style, r = 0) {
    if (w < 0) { x += w; w = -w; }
    if (h < 0) { y += h; h = -h; }
    r = Math.min(r, w / 2, h / 2);
    if (!(r > 0)) return this.path([["M", x, y], ["L", x + w, y], ["L", x + w, y + h], ["L", x, y + h], ["Z"]], style);
    return this.path([
      ["M", x + r, y], ["L", x + w - r, y], ...arcTo(x + w - r, y + r, r, -90, 0),
      ["L", x + w, y + h - r], ...arcTo(x + w - r, y + h - r, r, 0, 90),
      ["L", x + r, y + h], ...arcTo(x + r, y + h - r, r, 90, 180),
      ["L", x, y + r], ...arcTo(x + r, y + r, r, 180, 270), ["Z"],
    ], style);
  }

  circle(x, y, r, style) { return this.path([["M", x + r, y], ...arcTo(x, y, r, 0, 360), ["Z"]], style); }

  line(x1, y1, x2, y2, style) { return this.path([["M", x1, y1], ["L", x2, y2]], style); }

  polyline(pts, style, close = false) {
    if (pts.length < 2) return this;
    return this.path([...pts.map((p, i) => [i ? "L" : "M", p[0], p[1]]), ...(close ? [["Z"]] : [])], style);
  }

  /** The logo shapes of brand.js. Its field lines are arcs with their own scale. */
  shapes(list, x, y, k, ink, accent = BRAND.accent) {
    for (const s of list) {
      if (s.role !== "arc") { this.path(move(s.cmds, k, x, y), { fill: s.role === "accent" ? accent : ink }); continue; }
      const at = s.at || { scale: 1, x: 0, y: 0 }, a = s.side > 0 ? [-s.ang, s.ang] : [180 - s.ang, 180 + s.ang];
      const cmds = [["M", s.cx + s.r * Math.cos(rad(a[0])), s.cy + s.r * Math.sin(rad(a[0]))], ...arcTo(s.cx, s.cy, s.r, ...a)];
      this.path(move(move(cmds, at.scale, at.x, at.y), k, x, y), { stroke: accent, width: s.sw * at.scale * k, cap: "round", opacity: s.step ? 0.5 : 1 });
    }
    return this;
  }

  width(str, { size = 8, font = "sans" } = {}) {
    return this.fonts.width(font, this.fonts.clean(font, String(str)), size);
  }

  /** One line of text. `y` is the baseline and `size` is in points. */
  text(str, x, y, { size = 8, font = "sans", color = BRAND.ink, align = "left", rotate = 0 } = {}) {
    str = this.fonts.clean(font, String(str ?? ""));
    if (!str) return this;
    const w = this.fonts.width(font, str, size), k = align === "right" ? 1 : align === "center" ? 0.5 : 0, a = rad(rotate);
    this.ops.push({ t: "text", str, x: x + this.ox - k * w * Math.cos(a), y: y + this.oy - k * w * Math.sin(a), size, font, color, rotate });
    return this;
  }

  /** Breaks text into lines that fit `max` mm. */
  wrap(str, max, style = {}) {
    const lines = [];
    for (const para of String(str ?? "").split("\n")) {
      let line = "";
      for (const word of para.split(" ")) {
        const next = line ? `${line} ${word}` : word;
        if (line && this.width(next, style) > max) { lines.push(line); line = word; } else line = next;
        while (this.width(line, style) > max && line.length > 1) { // a word longer than the line
          let n = line.length - 1;
          while (n > 1 && this.width(line.slice(0, n), style) > max) n--;
          lines.push(line.slice(0, n));
          line = line.slice(n);
        }
      }
      lines.push(line);
    }
    return lines;
  }

  /** `pix` is { w, h, data } with RGBA bytes, drawn as hard-edged cells. */
  pixels(pix, x, y, w, h) {
    this.ops.push({ t: "pixels", pix, x: x + this.ox, y: y + this.oy, w, h });
    return this;
  }

  clip(x, y, w, h, fn, r = 0) {
    const s = new Surface(this.fonts, this.w, this.h);
    s.ox = this.ox;
    s.oy = this.oy;
    this.ops.push({ t: "clip", cmds: s.rect(x, y, w, h, {}, r).ops[0].cmds });
    fn(this);
    this.ops.push({ t: "unclip" });
    return this;
  }

  /** `target` is { url } or { to } with the id of a place inside the document. */
  link(x, y, w, h, target) {
    this.ops.push({ t: "link", x: x + this.ox, y: y + this.oy, w, h, ...target });
    return this;
  }
}

const esc = (s) => String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
const f = (v) => +v.toFixed(3);
const data = (cmds) => cmds.map(([op, ...p]) => op + p.map(f).join(" ")).join("");
let clipId = 0;

function pixCanvas(pix) {
  if (pix.canvas) return pix.canvas;
  const c = document.createElement("canvas");
  c.width = pix.w;
  c.height = pix.h;
  c.getContext("2d").putImageData(new ImageData(new Uint8ClampedArray(pix.data), pix.w, pix.h), 0, 0);
  return (pix.canvas = c);
}

/** `file: true` writes a standalone file that carries the letters it uses; otherwise the page's fonts are used. */
export function toSVG(s, { file = false, title = "", background = null } = {}) {
  const used = {}, out = [];
  for (const o of s.ops) {
    if (o.t === "path") {
      const a = [`d="${data(o.cmds)}"`, `fill="${o.fill || "none"}"`];
      if (o.stroke) a.push(`stroke="${o.stroke}"`, `stroke-width="${f(o.width ?? 0.25)}"`);
      if (o.dash) a.push(`stroke-dasharray="${o.dash.join(" ")}"`);
      if (o.cap) a.push(`stroke-linecap="${o.cap}"`);
      if (o.join) a.push(`stroke-linejoin="${o.join}"`);
      if (o.opacity < 1) a.push(`opacity="${f(o.opacity)}"`);
      out.push(`<path ${a.join(" ")}/>`);
    } else if (o.t === "text") {
      const face = s.fonts.faces[o.font];
      used[o.font] ||= new Set([" "]);
      for (const c of o.str) used[o.font].add(c);
      const font = file ? `font-family="'${face.family}', Helvetica, Arial, sans-serif" font-weight="${face.weight}"` : `style="font-family:${face.screen};font-weight:400"`;
      out.push(`<text x="${f(o.x)}" y="${f(o.y)}" font-size="${f(o.size * PT)}" fill="${o.color}" ${font}${o.rotate ? ` transform="rotate(${f(o.rotate)} ${f(o.x)} ${f(o.y)})"` : ""}>${esc(o.str)}</text>`);
    } else if (o.t === "pixels") {
      out.push(`<image href="${pixCanvas(o.pix).toDataURL("image/png")}" x="${f(o.x)}" y="${f(o.y)}" width="${f(o.w)}" height="${f(o.h)}" preserveAspectRatio="none" style="image-rendering:pixelated"/>`);
    } else if (o.t === "clip") {
      const id = `fr-clip-${++clipId}`;
      out.push(`<clipPath id="${id}"><path d="${data(o.cmds)}"/></clipPath><g clip-path="url(#${id})">`);
    } else if (o.t === "unclip") {
      out.push("</g>");
    } else if (o.t === "link" && o.url) {
      out.push(`<a href="${esc(o.url)}" target="_blank" rel="noopener"><rect x="${f(o.x)}" y="${f(o.y)}" width="${f(o.w)}" height="${f(o.h)}" fill="transparent"/></a>`);
    }
  }
  const [w, h] = [f(s.w), f(s.h)];
  return [
    `<svg xmlns="http://www.w3.org/2000/svg" ${file ? `width="${w}mm" height="${h}mm" ` : ""}viewBox="0 0 ${w} ${h}" style="font-kerning:none;font-variant-ligatures:none">`,
    title ? `<title>${esc(title)}</title>` : "",
    file ? `<style>${s.fonts.embed(used)}</style>` : "",
    background ? `<rect width="${w}" height="${h}" fill="${background}"/>` : "",
    ...out, "</svg>",
  ].join("");
}

const trace = (g, cmds) => {
  g.beginPath();
  for (const [op, ...p] of cmds) {
    if (op === "M") g.moveTo(...p);
    else if (op === "L") g.lineTo(...p);
    else if (op === "C") g.bezierCurveTo(...p);
    else g.closePath();
  }
};

export function toCanvas(s, dpi = 300, background = "#ffffff") {
  const c = document.createElement("canvas"), k = dpi / 25.4;
  c.width = Math.round(s.w * k);
  c.height = Math.round(s.h * k);
  const g = c.getContext("2d");
  g.scale(c.width / s.w, c.height / s.h);
  g.fillStyle = background;
  g.fillRect(0, 0, s.w, s.h);
  g.fontKerning = "none";
  g.imageSmoothingEnabled = false;
  for (const o of s.ops) {
    if (o.t === "path") {
      g.save();
      g.globalAlpha = o.opacity ?? 1;
      trace(g, o.cmds);
      if (o.fill) { g.fillStyle = o.fill; g.fill(); }
      if (o.stroke) {
        g.strokeStyle = o.stroke;
        g.lineWidth = o.width ?? 0.25;
        g.setLineDash(o.dash || []);
        g.lineCap = o.cap || "butt";
        g.lineJoin = o.join || "miter";
        g.stroke();
      }
      g.restore();
    } else if (o.t === "text") {
      const big = 40, q = (o.size * PT) / big; // browsers round tiny font sizes, so draw scaled
      g.save();
      g.translate(o.x, o.y);
      g.rotate(rad(o.rotate));
      g.scale(q, q);
      g.font = `400 ${big}px ${s.fonts.faces[o.font].screen}`;
      g.fillStyle = o.color;
      g.fillText(o.str, 0, 0);
      g.restore();
    } else if (o.t === "pixels") {
      g.drawImage(pixCanvas(o.pix), o.x, o.y, o.w, o.h);
    } else if (o.t === "clip") {
      g.save();
      trace(g, o.cmds);
      g.clip();
    } else if (o.t === "unclip") {
      g.restore();
    }
  }
  return c;
}
