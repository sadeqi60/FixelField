import { lockupSVG, markSVG } from "./brand.js";
import studioView from "./studio.js";

const $ = (id) => document.getElementById(id);
const loaderEl = $("loader"), loaderBar = $("loader-bar"), loaderMsg = $("loader-msg");
const datasetEl = $("dataset");
const refsModal = $("refs-modal"), reportModal = $("report-modal");
let studio = null;

$("loader-logo").innerHTML = markSVG(72, { live: true });
$("logo").innerHTML = lockupSVG(40, { live: true });

$("theme-toggle").addEventListener("click", () => {
  const next = document.documentElement.dataset.theme === "dark" ? "light" : "dark";
  document.documentElement.dataset.theme = next;
  try { localStorage.setItem("fx-field-theme", next); } catch (_) { /* private window */ }
  studio?.setTheme(next);
});

// ── Dialogs and the export menu ───────────────────────────────────────
let returnFocus = null;
function openModal(modal) {
  returnFocus = document.activeElement;
  modal.hidden = false;
  modal.querySelector("[data-close]").focus();
}
function closeModals() {
  if (refsModal.hidden && reportModal.hidden) return;
  refsModal.hidden = reportModal.hidden = true;
  returnFocus?.focus();
}
for (const modal of [refsModal, reportModal]) {
  modal.addEventListener("click", (e) => { if (e.target === modal || e.target.closest("[data-close]")) closeModals(); });
}

const exportBtn = $("btn-export"), exportMenu = $("export-menu");
function toggleExportMenu(open) {
  exportMenu.hidden = !open;
  exportBtn.setAttribute("aria-expanded", String(open));
}
exportBtn.addEventListener("click", (e) => { e.stopPropagation(); toggleExportMenu(exportMenu.hidden); });
exportMenu.addEventListener("click", (e) => {
  const item = e.target.closest("[data-export]");
  if (item) studio?.exportAs(item.dataset.export);
});
document.addEventListener("click", () => toggleExportMenu(false));
document.addEventListener("keydown", (e) => {
  if (e.key !== "Escape") return;
  toggleExportMenu(false);
  closeModals();
});
$("btn-clear").addEventListener("click", () => studio?.clear());

// ── References ────────────────────────────────────────────────────────
let refs = null;
let refsGroup = "";
const refsList = $("refs-list"), refsSearch = $("refs-search"), refsFilters = $("refs-filters");
const esc = (s) => String(s || "").replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

function renderReferences() {
  const q = refsSearch.value.trim().toLowerCase();
  const items = refs.references.filter((r) =>
    (!refsGroup || r.pipeline === refsGroup) &&
    (!q || `${r.authors} ${r.year} ${r.title} ${r.venue} ${r.doi} ${r.note} ${r.pipeline}`.toLowerCase().includes(q)));
  $("refs-sub").textContent = items.length === refs.count ? `${refs.count} papers behind the methods` : `${items.length} of ${refs.count} papers`;
  const groups = new Map();
  for (const r of items) groups.set(r.pipeline, [...(groups.get(r.pipeline) || []), r]);
  refsList.innerHTML = [...groups].map(([name, list]) => `<h3>${esc(name)}</h3>` + list.map((r) => `
    <div class="ref">
      <span class="ref-num">${r.id}</span>
      <div>
        <div class="ref-title">${esc(r.title)}</div>
        <div class="ref-by">${esc(r.authors)} (${r.year}). ${esc(r.venue)}${r.doi ? ` <a href="${esc(r.url)}" target="_blank" rel="noopener">${esc(r.doi)}</a>` : ""}</div>
        <div class="ref-note">${esc(r.note)}</div>
      </div>
    </div>`).join("")).join("") || `<p class="empty">Nothing matches “${esc(refsSearch.value)}”.</p>`;
}

$("btn-refs").addEventListener("click", async () => {
  openModal(refsModal);
  if (!refs) {
    try {
      refs = await (await fetch("/api/references")).json();
    } catch (_) {
      refsList.innerHTML = `<p class="empty">The references could not be loaded. Check that ffserver is still running.</p>`;
      return;
    }
    const count = (p) => refs.references.filter((r) => r.pipeline === p).length;
    refsFilters.innerHTML = [["", "All", refs.count], ...(refs.pipelines || []).map((p) => [p, p, count(p)])]
      .map(([v, label, n]) => `<button type="button" data-group="${esc(v)}">${esc(label)}<span>${n}</span></button>`).join("");
    refsFilters.addEventListener("click", (e) => {
      const b = e.target.closest("button");
      if (!b) return;
      refsGroup = b.dataset.group;
      markGroup();
      renderReferences();
    });
    markGroup();
  }
  renderReferences();
});
const markGroup = () => refsFilters.querySelectorAll("button").forEach((b) => b.classList.toggle("on", b.dataset.group === refsGroup));
refsSearch.addEventListener("input", () => { if (refs) renderReferences(); });

async function copyWithNote(btn, text) {
  if (!refs) return;
  const label = btn.textContent;
  try { await navigator.clipboard.writeText(text()); btn.textContent = "Copied"; }
  catch (_) { btn.textContent = "Copy blocked"; }
  setTimeout(() => { btn.textContent = label; }, 1400);
}
$("btn-copy-bib").addEventListener("click", (e) => copyWithNote(e.currentTarget, () => refs.bibtex));
$("btn-copy-txt").addEventListener("click", (e) => copyWithNote(e.currentTarget, () => refs.plain_text));
$("btn-dl-bib").addEventListener("click", () => {
  if (!refs) return;
  const a = document.createElement("a");
  a.href = URL.createObjectURL(new Blob([refs.bibtex], { type: "application/x-bibtex" }));
  a.download = "fixelfield_references.bib";
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
});

// ── Report ────────────────────────────────────────────────────────────
$("btn-report").addEventListener("click", () => {
  $("report-frame").src = `/api/report/html?t=${Date.now()}`;
  openModal(reportModal);
});
$("btn-print-report").addEventListener("click", () => $("report-frame").contentWindow?.print());
$("btn-dl-html").addEventListener("click", () => studio?.exportAs("html"));
$("btn-dl-zip").addEventListener("click", () => studio?.exportAs("zip"));

// ── Server link ───────────────────────────────────────────────────────
// The studio reads and writes a small model; requests written to it go to the local server.
function createModel(initial, engine) {
  const state = {
    payload: initial.payload || {},
    selection: initial.selection || {},
    dag_state: {},
    preset: "beta_ftg",
    engine,
    report_request: {},
    report_result: {},
    input_request: {},
    input_state: initial.input_state || { files: [], loaded: "", report: null },
  };
  const listeners = new Map();
  const sent = { input: "", report: "" };
  const emit = (key) => (listeners.get(`change:${key}`) || []).forEach((cb) => { try { cb(); } catch (e) { console.error(e); } });

  function updateHeader() {
    const meta = state.payload?.metadata;
    const open = !!meta?.file_name;
    const n = (state.payload?.recordings || []).length;
    datasetEl.textContent = open ? `${meta.file_name}, ${n} recording${n === 1 ? "" : "s"}` : "No recording open";
    datasetEl.classList.toggle("on", open);
    for (const id of ["btn-export", "btn-report", "btn-clear"]) $(id).disabled = !open;
    if (open) $("report-sub").textContent = meta.file_name;
  }

  async function post(url, body) {
    document.body.classList.add("working");
    try {
      const resp = await fetch(url, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });
      if (!resp.ok) throw new Error(resp.status === 413 ? "The file is too large to send. Copy it into the data folder and open it from the list." : `The server answered ${resp.status}.`);
      return await resp.json();
    } catch (err) {
      throw err instanceof TypeError ? new Error("The local server is not answering. Check that ffserver is still running.") : err;
    } finally {
      document.body.classList.remove("working");
    }
  }

  async function sendInput(req) {
    try {
      const data = await post("/api/input", req);
      if (data.selection) state.selection = data.selection;
      if (data.payload) { state.payload = data.payload; emit("payload"); }
      if (data.input_state) { state.input_state = data.input_state; emit("input_state"); }
    } catch (err) {
      state.input_state = { ...state.input_state, id: req.id, error: err.message };
      emit("input_state");
    }
    updateHeader();
  }
  async function sendReport(req) {
    try { state.report_result = await post("/api/export", req); }
    catch (err) { state.report_result = { id: req.id, ok: false, error: err.message }; }
    emit("report_result");
  }

  updateHeader();
  return {
    get: (k) => state[k],
    set: (k, v) => { state[k] = v; },
    on: (evt, cb) => listeners.set(evt, [...(listeners.get(evt) || []), cb]),
    off: (evt, cb) => listeners.set(evt, (listeners.get(evt) || []).filter((x) => x !== cb)),
    save_changes() {
      const i = state.input_request, r = state.report_request;
      if (i?.id && i.id !== sent.input) { sent.input = i.id; sendInput(i); }
      if (r?.id && r.id !== sent.report) { sent.report = r.id; sendReport(r); }
    },
  };
}

async function boot() {
  try {
    const [health, initial] = await Promise.all(["/api/health", "/api/state"].map(async (u) => {
      const r = await fetch(u);
      if (!r.ok) throw new Error(`${u} answered ${r.status}`);
      return r.json();
    }));
    loaderBar.style.transform = "scaleX(0.7)";
    // labels are measured on a canvas, so the fonts must be there first
    await Promise.all([400, 500, 600].map((w) => document.fonts.load(`${w} 14px "IBM Plex Sans"`))).catch(() => {});
    const engine = `${health.backend || "ffcore"} ${health.version || ""}`.trim();
    studio = studioView.render({ model: createModel(initial, engine), el: $("studio-mount") });
    loaderBar.style.transform = "scaleX(1)";
    loaderEl.classList.add("done");
    setTimeout(() => loaderEl.remove(), 320);
  } catch (err) {
    console.error(err);
    loaderEl.classList.add("failed");
    loaderMsg.textContent = "FixelField could not reach its local server. Start ffserver, then reload this page.";
  }
}
boot();
