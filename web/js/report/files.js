// Writes PDF and ZIP files in the browser without outside libraries, so reports work offline and nothing leaves the
// computer. The PDF writer replays a Surface: vector paths, selectable text with embedded fonts, cells and links.
import { PT } from "./fonts.js";

const enc = new TextEncoder();
const n = (v) => String(+v.toFixed(4));
const MM = 72 / 25.4;

async function deflate(bytes, format = "deflate") {
  const stream = new Blob([bytes]).stream().pipeThrough(new CompressionStream(format));
  return new Uint8Array(await new Response(stream).arrayBuffer());
}

const hex = (v, w) => v.toString(16).padStart(w, "0");
/** Text for titles and bookmarks, as UTF-16. */
const pdfText = (s) => `<feff${Array.from({ length: s.length }, (_, i) => hex(s.charCodeAt(i), 4)).join("")}>`;
const pdfUrl = (s) => `(${encodeURI(decodeURI(s)).replace(/[\\()]/g, "\\$&")})`;
const rgb = (c) => [1, 3, 5].map((i) => n(parseInt(c.slice(i, i + 2), 16) / 255)).join(" ");
const CAP = { butt: 0, round: 1, square: 2 }, JOIN = { miter: 0, round: 1, bevel: 2 };

/**
 * `pages`: Surfaces. `outline`: [{ title, page }] with pages from 0. `pageOf(id)`: page of a place inside the document.
 */
export async function writePDF(pages, { title, subject = "", outline = [], pageOf = () => null }) {
  const objects = [], add = (body = null) => objects.push(body), used = {}, alphas = new Map(), pics = new Map();
  const stream = async (bytes, dict = "") => {
    const z = await deflate(bytes);
    return [`<< ${dict} /Filter /FlateDecode /Length ${z.length} >>\nstream\n`, z, "\nendstream"];
  };
  const catalog = add(), tree = add(), resources = add();
  const fonts = pages[0].fonts.faces, fontNo = Object.keys(fonts);

  const draw = (s) => {
    const out = [`${n(MM)} 0 0 ${n(-MM)} 0 ${n(s.h * MM)} cm`]; // from here on in mm from the top left
    const outlinePath = (cmds) => cmds.map(([op, ...p]) => (op === "Z" ? "h" : `${p.map(n).join(" ")} ${op.toLowerCase()}`)).join(" ");
    for (const o of s.ops) {
      if (o.t === "path") {
        if (!o.fill && !o.stroke) continue;
        const a = o.opacity ?? 1;
        if (a < 1) {
          if (!alphas.has(a)) alphas.set(a, `A${alphas.size}`);
          out.push(`q /${alphas.get(a)} gs`);
        }
        if (o.fill) out.push(`${rgb(o.fill)} rg`);
        if (o.stroke) out.push(`${rgb(o.stroke)} RG ${n(o.width ?? 0.25)} w ${CAP[o.cap] ?? 0} J ${JOIN[o.join] ?? 0} j [${(o.dash || []).join(" ")}] 0 d`);
        out.push(outlinePath(o.cmds), o.fill && o.stroke ? "B" : o.fill ? "f" : "S");
        if (a < 1) out.push("Q");
      } else if (o.t === "text") {
        const face = fonts[o.font], r = (o.rotate * Math.PI) / 180, c = Math.cos(r), q = Math.sin(r);
        used[o.font] ||= new Set([" "]);
        for (const ch of o.str) used[o.font].add(ch);
        out.push(`BT /F${fontNo.indexOf(o.font)} ${n(o.size * PT)} Tf ${rgb(o.color)} rg ${n(c)} ${n(q)} ${n(q)} ${n(-c)} ${n(o.x)} ${n(o.y)} Tm <${[...o.str].map((ch) => hex(face.ttf.gid(ch), 4)).join("")}> Tj ET`);
      } else if (o.t === "pixels") {
        if (!pics.has(o.pix)) pics.set(o.pix, `I${pics.size}`);
        out.push(`q ${n(o.w)} 0 0 ${n(-o.h)} ${n(o.x)} ${n(o.y + o.h)} cm /${pics.get(o.pix)} Do Q`);
      } else if (o.t === "clip") out.push(`q ${outlinePath(o.cmds)} W n`);
      else if (o.t === "unclip") out.push("Q");
    }
    return enc.encode(out.join("\n"));
  };

  const pageIds = pages.map(() => add());
  for (const [i, s] of pages.entries()) {
    const content = add(await stream(draw(s)));
    const links = s.ops.filter((o) => o.t === "link").map((o) => {
      const box = [o.x, s.h - o.y - o.h, o.x + o.w, s.h - o.y].map((v) => n(v * MM)).join(" "), to = o.to == null ? null : pageOf(o.to);
      if (!o.url && to == null) return "";
      return `${add(`<< /Type /Annot /Subtype /Link /Rect [${box}] /Border [0 0 0] ${o.url ? `/A << /S /URI /URI ${pdfUrl(o.url)} >>` : `/Dest [${pageIds[to]} 0 R /Fit]`} >>`)} 0 R`;
    }).filter(Boolean);
    objects[pageIds[i] - 1] = `<< /Type /Page /Parent ${tree} 0 R /MediaBox [0 0 ${n(s.w * MM)} ${n(s.h * MM)}] /Resources ${resources} 0 R /Contents ${content} 0 R${links.length ? ` /Annots [${links.join(" ")}]` : ""} >>`;
  }
  objects[tree - 1] = `<< /Type /Pages /Count ${pages.length} /Kids [${pageIds.map((p) => `${p} 0 R`).join(" ")}] >>`;

  const fontRefs = [];
  let tag = 0;
  for (const [key, set] of Object.entries(used)) {
    const { ttf, ps } = fonts[key], k = 1000 / ttf.upm, name = `FXFLD${String.fromCharCode(65 + tag++)}+${ps}`, chars = [...set].sort((a, b) => ttf.gid(a) - ttf.gid(b));
    const bytes = ttf.subset(set), file = add(await stream(bytes, `/Length1 ${bytes.length}`));
    const desc = add(`<< /Type /FontDescriptor /FontName /${name} /Flags ${key === "mono" ? 5 : 4} /FontBBox [${ttf.box.map((v) => Math.round(v * k)).join(" ")}] /ItalicAngle 0 /Ascent ${Math.round(ttf.ascent * k)} /Descent ${Math.round(ttf.descent * k)} /CapHeight 698 /StemV 80 /FontFile2 ${file} 0 R >>`);
    const cid = add(`<< /Type /Font /Subtype /CIDFontType2 /BaseFont /${name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor ${desc} 0 R /CIDToGIDMap /Identity /W [${chars.map((c) => `${ttf.gid(c)} [${n(ttf.advance(ttf.gid(c)) * k)}]`).join(" ")}] >>`);
    const lines = chars.map((c) => `<${hex(ttf.gid(c), 4)}> <${Array.from({ length: c.length }, (_, i) => hex(c.charCodeAt(i), 4)).join("")}>`), blocks = [];
    for (let i = 0; i < lines.length; i += 100) blocks.push(`${Math.min(100, lines.length - i)} beginbfchar\n${lines.slice(i, i + 100).join("\n")}\nendbfchar`);
    const uni = add(await stream(enc.encode(`/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def /CMapName /Adobe-Identity-UCS def /CMapType 2 def 1 begincodespacerange <0000> <ffff> endcodespacerange\n${blocks.join("\n")}\nendcmap CMapName currentdict /CMap defineresource pop end end`)));
    fontRefs.push(`/F${fontNo.indexOf(key)} ${add(`<< /Type /Font /Subtype /Type0 /BaseFont /${name} /Encoding /Identity-H /DescendantFonts [${cid} 0 R] /ToUnicode ${uni} 0 R >>`)} 0 R`);
  }
  const picRefs = [];
  for (const [pix, name] of pics) {
    const plain = new Uint8Array(pix.w * pix.h * 3);
    for (let i = 0; i < pix.w * pix.h; i++) for (let c = 0; c < 3; c++) plain[3 * i + c] = pix.data[4 * i + c];
    picRefs.push(`/${name} ${add(await stream(plain, `/Type /XObject /Subtype /Image /Width ${pix.w} /Height ${pix.h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Interpolate false`))} 0 R`);
  }
  objects[resources - 1] = `<< /Font << ${fontRefs.join(" ")} >> /XObject << ${picRefs.join(" ")} >> /ExtGState << ${[...alphas].map(([a, name]) => `/${name} << /ca ${n(a)} /CA ${n(a)} >>`).join(" ")} >> >>`;

  let marks = "";
  if (outline.length) {
    const top = add(), ids = outline.map(() => add());
    outline.forEach((o, i) => {
      objects[ids[i] - 1] = `<< /Title ${pdfText(o.title)} /Parent ${top} 0 R /Dest [${pageIds[o.page]} 0 R /Fit]${i ? ` /Prev ${ids[i - 1]} 0 R` : ""}${ids[i + 1] ? ` /Next ${ids[i + 1]} 0 R` : ""} >>`;
    });
    objects[top - 1] = `<< /Type /Outlines /First ${ids[0]} 0 R /Last ${ids.at(-1)} 0 R /Count ${ids.length} >>`;
    marks = ` /Outlines ${top} 0 R /PageMode /UseOutlines`;
  }
  objects[catalog - 1] = `<< /Type /Catalog /Pages ${tree} 0 R /Lang (en-US) /ViewerPreferences << /DisplayDocTitle true >>${marks} >>`;
  const info = add(`<< /Title ${pdfText(title)} /Subject ${pdfText(subject)} /Creator (FixelField) /Producer (FixelField) >>`);

  const parts = [new Uint8Array([...enc.encode("%PDF-1.5\n%"), 0xe2, 0xe3, 0xcf, 0xd3, 10])], offsets = [];
  let size = parts[0].length;
  const push = (x) => { const b = typeof x === "string" ? enc.encode(x) : x; parts.push(b); size += b.length; };
  objects.forEach((body, i) => {
    offsets.push(size);
    push(`${i + 1} 0 obj\n`);
    [body].flat().forEach(push);
    push("\nendobj\n");
  });
  const start = size;
  push(`xref\n0 ${objects.length + 1}\n0000000000 65535 f \n${offsets.map((o) => `${String(o).padStart(10, "0")} 00000 n \n`).join("")}trailer\n<< /Size ${objects.length + 1} /Root ${catalog} 0 R /Info ${info} 0 R >>\nstartxref\n${start}\n%%EOF\n`);
  return new Blob(parts, { type: "application/pdf" });
}

const CRC = Uint32Array.from({ length: 256 }, (_, i) => { for (let k = 0; k < 8; k++) i = i & 1 ? (i >>> 1) ^ 0xedb88320 : i >>> 1; return i; });
const crc32 = (b) => { let c = -1; for (const v of b) c = CRC[(c ^ v) & 255] ^ (c >>> 8); return (c ^ -1) >>> 0; };

/** `files`: [[path, string | Blob | Uint8Array]] */
export async function writeZIP(files) {
  const now = new Date(), time = (now.getHours() << 11) | (now.getMinutes() << 5) | (now.getSeconds() >> 1), date = ((now.getFullYear() - 1980) << 9) | ((now.getMonth() + 1) << 5) | now.getDate();
  const parts = [], central = [];
  let off = 0;
  for (const [path, body] of files) {
    const raw = body instanceof Uint8Array ? body : new Uint8Array(await new Blob([body]).arrayBuffer()), z = await deflate(raw, "deflate-raw"), name = enc.encode(path);
    const fixed = new DataView(new ArrayBuffer(26)); // the part that both headers share
    [20, 0x0800, 8, time, date].forEach((v, i) => fixed.setUint16(2 * i, v, true));
    [crc32(raw), z.length, raw.length].forEach((v, i) => fixed.setUint32(10 + 4 * i, v, true));
    fixed.setUint16(22, name.length, true);
    const shared = new Uint8Array(fixed.buffer), end = new DataView(new ArrayBuffer(14));
    end.setUint32(10, off, true);
    parts.push(new Uint8Array([0x50, 0x4b, 3, 4]), shared, name, z);
    central.push(new Uint8Array([0x50, 0x4b, 1, 2, 20, 0]), shared, new Uint8Array(end.buffer).slice(4 - 4), name);
    off += 30 + name.length + z.length;
  }
  const size = central.reduce((a, b) => a + b.length, 0), tail = new DataView(new ArrayBuffer(22));
  tail.setUint32(0, 0x06054b50, true);
  tail.setUint16(8, files.length, true);
  tail.setUint16(10, files.length, true);
  tail.setUint32(12, size, true);
  tail.setUint32(16, off, true);
  return new Blob([...parts, ...central, new Uint8Array(tail.buffer)], { type: "application/zip" });
}
