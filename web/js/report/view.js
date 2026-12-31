// The Reports window, as in FixelLead: pick a report, look at its pages, and save it as a PDF, save all reports as one
// PDF, or save a bundle with every report, figure and table on its own. Everything is made in the browser.
import { figureSheet, frontMatter } from "./doc.js";
import { writePDF, writeZIP } from "./files.js";
import { loadReportFonts } from "./fonts.js";
import { buildReport, facts, readCase, reportList } from "./reports.js";
import { toCanvas, toSVG } from "./surface.js";

const esc = (s) => String(s ?? "").replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
const slug = (s) => String(s).normalize("NFKD").replace(/[–−]/g, "-").replace(/[^\w\s.-]/g, "").trim().replace(/[\s_]+/g, "_").replace(/\.+$/, "").slice(0, 60);
const count = (n, one) => `${n} ${n === 1 ? one : `${one}s`}`;
const breathe = () => new Promise((r) => setTimeout(r, 0));
const cell = (v) => `"${String(v ?? "").replace(/"/g, '""')}"`;
const csv = (rows) => `\ufeff${rows.map((r) => r.map(cell).join(",")).join("\r\n")}\r\n`; // the mark lets spreadsheets read UTF-8

// PNG chunk that says 300 dots per inch, so that pictures open at their printed size
const DPI = new Uint8Array([0, 0, 0, 9, 112, 72, 89, 115, 0, 0, 46, 35, 0, 0, 46, 35, 1, 120, 165, 63, 118]);
async function png(surface) {
  const blob = await new Promise((res) => toCanvas(surface, 300).toBlob(res, "image/png"));
  if (!blob) throw new Error("A figure is too large to save");
  return new Blob([blob.slice(0, 33), DPI, blob.slice(33)], { type: "image/png" });
}

function save(blob, name) {
  const a = document.createElement("a");
  a.href = URL.createObjectURL(blob);
  a.download = name;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(a.href), 20000);
}

/**
 * `modal`: the window's element. `source`: { payload(), references(), canvas() }, where canvas() gives the canvas as SVG
 * text or an empty string.
 */
export function createReportsView({ modal, source }) {
  const $ = (s) => modal.querySelector(s), nav = $("#rep-nav"), pages = $("#rep-pages"), info = $("#rep-info"), status = $("#rep-state");
  let fonts = null, refs = null, papers = null, k = null, payload = null, current = "summary", busy = false, built = new Map(), typing = 0;

  const state = (t) => { status.textContent = t; };
  const options = () => ({ caseLabel: $("#rep-label").value.trim(), names: $("#rep-names").checked, date: new Date().toLocaleDateString("en-GB", { day: "numeric", month: "long", year: "numeric" }) });
  const report = (id) => {
    const o = options(), key = JSON.stringify([id, o]);
    if (!built.has(key)) built.set(key, buildReport(id, k, fonts, refs, o));
    return built.get(key);
  };
  const ready = () => reportList(k).filter((r) => r.ready === true).map((r) => r.id);
  const base = () => ["FixelField", slug(options().caseLabel)].filter(Boolean).join("_");
  const fileOf = (d) => `${d.meta.no}_${slug(d.meta.title)}`;

  function setBusy(on) {
    busy = on;
    for (const b of modal.querySelectorAll("[data-rep], #rep-label, #rep-names")) b.disabled = on || !k;
    modal.setAttribute("aria-busy", String(on));
  }

  /** Reads the open recording. Does nothing when it was read already. */
  async function prepare() {
    const now = source.payload();
    if (k && payload === now) return;
    if (!now?.metadata?.file_name) throw new Error("Open a recording first.");
    [fonts, papers] = await Promise.all([loadReportFonts(), papers || source.references()]);
    refs = new Map(papers.references.map((r) => [r.key, r]));
    built = new Map();
    payload = now;
    k = readCase(now);
    if (reportList(k).find((r) => r.id === current)?.ready !== true) current = "summary";
  }

  function paint() {
    const all = reportList(k);
    nav.innerHTML = all.map((r) => `<button type="button" data-id="${r.id}" class="${r.id === current ? "on" : ""}" ${r.id === current ? 'aria-current="true"' : ""} ${r.ready === true ? "" : `title="${esc(r.ready)}"`}><i>${r.no}</i><b>${esc(r.title)}</b>${r.ready === true ? "" : "<small>No data</small>"}</button>`).join("");
    const r = all.find((q) => q.id === current), on = r.ready === true;
    for (const b of modal.querySelectorAll("[data-rep=one], [data-rep=parts]")) b.disabled = busy || !on;
    if (!on) {
      info.textContent = "";
      pages.innerHTML = `<p class="rep-none"><strong>This report cannot be written.</strong> ${esc(r.ready)}</p>`;
      return;
    }
    const d = report(current);
    info.textContent = [count(d.pages.length, "page"), count(d.figures.length, "figure"), count(d.cites.size, "reference")].join(", ");
    pages.innerHTML = d.finished().map((s, i) => `<div class="rep-page" role="img" aria-label="Page ${i + 1} of ${d.pages.length}">${toSVG(s)}</div>`).join("");
  }

  async function open() {
    if (!k || payload !== source.payload()) {
      k = null;
      nav.innerHTML = info.textContent = "";
      pages.innerHTML = '<p class="rep-none">Writing the reports</p>';
    }
    setBusy(true);
    state("");
    try {
      await prepare();
      setBusy(false);
      paint();
    } catch (err) {
      console.error(err);
      k = null;
      setBusy(false);
      pages.innerHTML = `<p class="rep-none"><strong>The reports could not be written.</strong> ${esc(err.message)}</p>`;
    }
  }

  // ---- Files ----
  const onePDF = (d) => writePDF(d.finished(), { title: `FixelField: ${d.meta.title}`, subject: [d.meta.caseLabel, d.meta.date].filter(Boolean).join(", ") });

  async function completePDF() {
    const o = options(), docs = ready().map(report), meta = { ...o, facts: facts(k, o) }, front = frontMatter(fonts, meta, docs, k.hero?.draw), start = new Map(), all = [front.cover, front.toc];
    for (const d of docs) {
      start.set(d.meta.id, all.length);
      all.push(...d.finished({ offset: all.length, total: front.total }));
    }
    return writePDF(all, { title: "FixelField session report", subject: [o.caseLabel, o.date].filter(Boolean).join(", "), pageOf: (id) => start.get(id), outline: [{ title: "Contents", page: 1 }, ...docs.map((d) => ({ title: `${d.meta.no} ${d.meta.title}`, page: start.get(d.meta.id) }))] });
  }

  /** Figures as SVG and 300 dpi PNG, and tables as CSV, of one report. */
  async function parts(d, figures, tables) {
    const out = [];
    for (let i = 0; i < d.figures.length; i += 6) { // six pictures at a time: quick, and light on memory
      out.push(...(await Promise.all(d.figures.slice(i, i + 6).map(async (f) => {
        const s = figureSheet(fonts, f, d.meta), name = `${figures}Figure_${String(f.no).padStart(2, "0")}_${slug(f.title)}`;
        return [[`${name}.svg`, toSVG(s, { file: true, title: f.title, background: "#ffffff" })], [`${name}.png`, await png(s)]];
      }))).flat());
    }
    for (const t of d.tables) out.push([`${tables}${slug(t.name)}.csv`, csv([t.cols, ...t.rows])]);
    return out;
  }

  /** The computed results. The file name stays out unless the person asked for file names. */
  function results(names) {
    if (names) return JSON.stringify(payload);
    const { file_name, ...metadata } = payload.metadata;
    return JSON.stringify({ ...payload, metadata }).replaceAll(JSON.stringify(file_name).slice(1, -1), "recording");
  }

  async function bundle() {
    const o = options(), docs = ready().map(report), top = `${base()}/`, files = [[`${top}${base()}_complete_report.pdf`, await completePDF()]];
    for (const d of docs) {
      state(`Bundle: ${d.meta.title.toLowerCase()}`);
      await breathe();
      files.push([`${top}reports/${fileOf(d)}.pdf`, await onePDF(d)], ...(await parts(d, `${top}figures/${fileOf(d)}/`, `${top}tables/${fileOf(d)}/`)));
    }
    const canvas = source.canvas(o.names), missing = reportList(k).filter((r) => r.ready !== true);
    if (canvas) files.push([`${top}figures/canvas.svg`, canvas]);
    files.push([`${top}data/results.json`, results(o.names)], [`${top}references/references.bib`, papers.bibtex], [`${top}references/references.txt`, `\ufeff${papers.plain_text}`]);
    files.push([`${top}README.txt`, `\ufeff${[
      "FixelField session bundle", [o.caseLabel, o.date].filter(Boolean).join(", "), "",
      `${base()}_complete_report.pdf   all reports in one file`, "reports/      each report as its own PDF, with its own references", "figures/      every figure as SVG (editable) and PNG (300 dpi)", "tables/       every table as CSV", "data/         the computed results as JSON", "references/   the papers, as BibTeX and plain text", "",
      ...(missing.length ? ["Not reported for this session:", ...missing.map((r) => `- ${r.title}: ${r.ready}`), ""] : []),
      "Check these files for patient information before you share them.", "For research. Not for treatment decisions.",
    ].join("\r\n")}\r\n`]);
    state("Packing the bundle");
    return writeZIP(files);
  }

  const JOBS = {
    one: ["Writing the PDF", async () => { const d = report(current); return [await onePDF(d), `${base()}_${fileOf(d)}.pdf`]; }],
    parts: ["Saving the figures and tables", async () => { const d = report(current); return [await writeZIP(await parts(d, "figures/", "tables/")), `${base()}_${fileOf(d)}_figures_tables.zip`]; }],
    all: ["Writing the complete PDF", async () => [await completePDF(), `${base()}_complete_report.pdf`]],
    bundle: ["Preparing the bundle", async () => [await bundle(), `${base()}_bundle.zip`]],
  };

  /** Makes and saves one kind of file. Resolves to its name. */
  async function make(kind) {
    if (busy) return "";
    setBusy(true);
    state(JOBS[kind][0]);
    try {
      await breathe();
      await prepare();
      const [blob, name] = await JOBS[kind][1]();
      save(blob, name);
      state(`Saved ${name}`);
      return name;
    } catch (err) {
      state(`The download did not finish. ${err.message}`);
      throw err;
    } finally {
      setBusy(false);
      if (!modal.hidden && k) paint();
    }
  }

  modal.addEventListener("click", (e) => {
    const job = e.target.closest("[data-rep]"), pick = e.target.closest("#rep-nav [data-id]");
    if (job) make(job.dataset.rep).catch(console.error);
    if (!pick || busy) return;
    current = pick.dataset.id;
    paint();
    pages.scrollTop = 0;
    nav.querySelector(`[data-id="${current}"]`)?.focus();
  });
  $("#rep-label").addEventListener("input", () => { clearTimeout(typing); typing = setTimeout(() => { if (k && !busy) paint(); }, 300); });
  $("#rep-names").addEventListener("change", () => { if (k && !busy) paint(); });
  return { open, make };
}
