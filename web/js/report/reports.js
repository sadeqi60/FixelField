// The reports: one for each analysis, in the structure of the FixelLead reports. A report is written only when the
// recording holds what it needs. Each has its own key figures, figures, tables, limits and reference list.
import { C, ReportDoc } from "./doc.js";
import { bars, dots, leadArt, matrix, minus, num, plot, ramp, row, sessionHero, signed, span, spectraMap, spectrumSpan, spectrogram, stack } from "./figures.js";

const plural = (n, one, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;
const list = (a) => (a.length < 2 ? a.join("") : `${a.slice(0, -1).join(", ")} and ${a.at(-1)}`);
const uniq = (a) => [...new Set(a)];
const maxBy = (a, f) => a.reduce((m, v) => (!m || f(v) > f(m) ? v : m), null);
const words = (s) => String(s || "").replace(/([a-z])([A-Z])/g, "$1 $2").replace(/_/g, " ").toLowerCase().replace(/^./, (c) => c.toUpperCase()).replace(/^(Group|Program) (\w)$/, (_, a, b) => `${a} ${b.toUpperCase()}`).replace("Parkinsons", "Parkinson's");
const right = { align: "right" };
const fail = (p) => (Number.isFinite(p) ? (p < 0.0001 ? "p < 0.0001" : `p ${num(p, 4)}`) : "no p");

export function dateOf(iso, time = false) {
  const d = new Date(iso || NaN);
  return Number.isNaN(+d) ? "" : d.toLocaleString("en-GB", { day: "numeric", month: "long", year: "numeric", timeZone: "UTC", ...(time ? { hour: "2-digit", minute: "2-digit" } : {}) });
}

// ---- The recording ----
/** Sorts the payload for the reports. */
export function readCase(p) {
  const sides = ["Left", "Right"], groups = p.groups || [], of = (part, key) => sides.flatMap((side) => (p[part]?.hemispheres?.[side]?.[key] || []).map((q) => ({ ...q, hemisphere: side })));
  const k = {
    p, sides, groups, recordings: p.recordings || [], montage: p.montage || [], isStream: (r) => r.source === "BrainSenseTimeDomain",
    active: groups.find((g) => g.active && g.stage === "Final") || groups.find((g) => g.active) || null,
    arms: of("game_theory", "arms"), fits: of("game_theory", "stackelberg_fits"), risk: of("risk", "series"), backtest: of("risk", "backtest"), options: of("options", "series"), graphs: of("weave", "series"),
    trends: sides.filter((h) => p.trends?.[h]?.lfp?.length > 1).map((h) => p.trends[h]),
  };
  k.streams = k.recordings.filter(k.isStream);
  k.surveys = k.recordings.filter((r) => !k.isStream(r));
  // Utility with the engine's default weights, as in the app
  const w = p.game_theory?.default_weights || {};
  k.weights = { wb: w.wb ?? 1, wf: w.wf ?? 0.6, we: w.we ?? 0.5, tau: w.tau ?? 2 };
  k.arms = k.arms.map((a) => ({ ...a, U: k.weights.wb * a.beta_supp_mean - k.weights.wf * Math.max(0, a.ftg_db_mean - k.weights.tau) - k.weights.we * 6 * a.energy }));
  k.best = maxBy(k.arms, (a) => a.U);
  k.tails = k.risk.flatMap((s) => (s.targets?.beta?.arms || []).map((a) => ({ ...a, hemisphere: s.hemisphere }))).filter((a) => a.CVaR99 > 0);
  k.calm = maxBy(k.tails, (a) => -a.CVaR99);
  k.priced = k.options.flatMap((s) => (s.arms || []).map((a) => ({ ...a, hemisphere: s.hemisphere })));
  k.hero = sessionHero(k);
  return k;
}

const setting = (a) => `${a.pair}, ${num(a.stim_hz, 0)} Hz, ${num(a.amp, 1)} mA`;
const seriesName = (s) => (Number.isFinite(s.stim_hz) ? `${s.pair}, ${num(s.stim_hz, 0)} Hz` : s.label);

/** Colors by stimulation rate and dashes by sensing pair, the same on every page. */
function styler(items) {
  const rates = uniq(items.map((q) => q.stim_hz)).sort((a, b) => a - b), pairs = uniq(items.map((q) => q.pair)).sort();
  const palette = rates.length < 2 ? [C.ink] : rates.length === 2 ? [C.ink, C.accent] : rates.length === 3 ? [C.ink, C.accent, "#a3a3a9"] : rates.map((_, i) => ramp(i, rates.length));
  return (q) => ({ name: seriesName(q), color: palette[rates.indexOf(q.stim_hz)], dash: pairs.length > 1 && pairs.indexOf(q.pair) % 2 === 1 });
}

/** One panel per side of a value against amplitude, a curve per series. `get(series)` gives [[amp, value, sd]]. */
function byAmplitude(all, get, { yLabel, zero = false, h = 58, y = null }) {
  const style = styler(all), sides = uniq(all.map((q) => q.hemisphere)), values = all.flatMap((q) => get(q).flatMap(([, v, sd = 0]) => [v - sd, v + sd])), amps = all.flatMap((q) => get(q).map((r) => r[0]));
  const count = Math.max(...sides.map((side) => all.filter((q) => q.hemisphere === side).length));
  return row(sides.map((side) => plot(all.filter((q) => q.hemisphere === side).map((q) => ({ ...style(q), marks: true, width: 0.45, pts: get(q).map((r) => [r[0], r[1]]), err: get(q) })), {
    x: [-0.05 * Math.max(...amps, 1), Math.max(...amps, 1) * 1.05], y: y || span(values, { zero }), xLabel: "Amplitude, mA", yLabel, tag: side, h, keyRows: Math.ceil(count / 3),
  })));
}
const armSeries = (arms) => {
  const m = new Map();
  for (const a of arms) {
    const id = `${a.hemisphere}|${a.pair}|${a.stim_hz}`;
    if (!m.has(id)) m.set(id, { hemisphere: a.hemisphere, pair: a.pair, stim_hz: a.stim_hz, label: a.label, arms: [] });
    m.get(id).arms.push(a);
  }
  return [...m.values()].map((q) => ({ ...q, arms: q.arms.sort((a, b) => a.amp - b.amp) }));
};
const isSweep = (series) => series.some((q) => uniq((q.arms || []).map((a) => a.amp)).length > 1);

// ---- Notes that several reports share ----
const SHORT = "Some amplitudes were held for only a second or less. Their values rest on very few samples, so read them together with the time or the number of windows given.";
const RESEARCH = "FixelField is a research tool. The settings that score best here are summaries of one recorded session. Read them together with the clinical examination and approved programming procedures.";
const SOURCES = {
  spectra: { name: "Spectra and phase", refs: ["welch1967", "tinkhauser2017", "donoghue2020", "cohen2014", "bristowjohnson2005"], note: "Welch spectra with 2 s periodic Hann windows and 50% overlap, spectrograms with 1 s windows and 75% overlap, removal of the 1/f slope to find the beta peak, and zero-phase bandpass Hilbert phasors." },
  biomarkers: { name: "Beta and entrained gamma", refs: ["kuhn2006", "kuhn2009", "neumann2016", "swann2016", "wiest2021", "olaru2024"], note: "Beta is 13 to 30 Hz. Finely tuned gamma (FTG) that follows the stimulation is read around half the stimulation rate." },
  percept: { name: "Percept recordings", refs: ["thenaisie2021"], note: "The session report of the device holds the streamed and survey recordings, the leads, the impedances and the therapy groups." },
  game: { name: "Game theory", refs: ["vonneumann1944", "nash1950", "nash1951", "stackelberg1934", "thompson1933", "auer2002", "li2010", "sui2015"], note: "Utility over 2 s Hann windows, leaving out 0.5 s after each change of amplitude. Dose response as a sigmoid for beta and a hinge for FTG, with bootstrap bands from the 10th to the 90th percentile." },
  risk: { name: "Tail risk", refs: ["coles2001", "pickands1975", "balkema1974", "hosking1987", "ferro2003", "rockafellar2000", "kupiec1995"], note: "Causal fourth-order bandpass and moving RMS at 50 Hz, runs declustering at 100 ms, generalized Pareto fits, generalized extreme value fits on 1 s block maxima with one shape per series, and a Poisson model for the breach rate." },
  options: { name: "Option pricing", refs: ["uhlenbeck1930", "black1976", "nelson1990", "dixit1994", "little2013"], note: "Ornstein-Uhlenbeck estimate of the log envelope at steps of 20 ms, Black-76 expected payoffs and a 60-step Nelson-Ramaswamy binomial tree." },
  graphs: { name: "Graph signal processing", refs: ["shuman2013", "ortega2018", "fiedler1973", "chung1997", "takens1981", "fisher1993"], note: "Similarity graph over log spectra, with one node per amplitude or sensing pair, and the eigenvectors of its Laplacian." },
};

const chosen = (k, what) => (k[what].length ? true : "The recording holds no signal that this analysis can use.");

const REPORTS = [
  // ------------------------------------------------------------------------------------------------------------
  {
    id: "summary", title: "Session summary", subtitle: "What was recorded, the main results, and where each one is reported in full",
    ready: () => true,
    build(d, k, o, all) {
      const m = k.p.metadata || {};
      if (k.hero) d.figure({ title: "The session at a glance", caption: `${k.p.leads && Object.keys(k.p.leads).length ? `The leads${k.active ? ", with the stimulating contacts of the group in use in orange and the sensed pair in brackets" : ""}, and one` : "One"} recorded spectrum for each side.`, h: 84, draw: (s, w, h) => s.clip(0, 0, w, h, () => { s.rect(0, 0, w, h, { fill: C.night }); k.hero.draw(s, w, h); }, 1.4) });
      d.stats([
        { label: "Recordings", value: String(k.recordings.length), note: `${k.streams.length} streaming, ${k.surveys.length} survey` },
        k.montage.length > 0 && { label: "Survey pairs", value: String(k.montage.length), note: k.groups.length ? plural(k.groups.length, "therapy group") : "" },
        k.best && { label: "Highest utility", value: num(k.best.U, 2), note: `${k.best.hemisphere} ${setting(k.best)}, ${plural(k.best.n, "window")}` },
        k.calm && { label: "Lowest beta tail risk", value: num(k.calm.CVaR99, 2), note: `CVaR99, ${k.calm.hemisphere} ${setting(k.calm)}, ${num(k.calm.seconds, 1)} s` },
      ]);
      d.table({ title: "Session", name: "session", cols: [{ h: "Item", w: 40 }, { h: "Value", w: 134 }], rows: [
        o.names && ["File", m.file_name], ["Device", [m.device_name, m.device_model].filter(Boolean).join(" ")], ["Session", m.session_date && `${dateOf(m.session_date, true)} UTC`], ["Diagnosis", words(m.diagnosis)],
        ["Stimulation", (m.initial_stim_status || m.final_stim_status) && `${words(m.initial_stim_status) || "Unknown"} at the start, ${words(m.final_stim_status).toLowerCase() || "unknown"} at the end`], ["Battery", Number.isFinite(m.battery_pct) && `${num(m.battery_pct, 0)}%`], ["Data version", m.data_version],
      ].filter((r) => r && r[1]) });
      if (k.active) d.table({ title: `Therapy in use: ${words(k.active.group_id)}`, name: "therapy_in_use", cols: [{ h: "Side", w: 16 }, { h: "Cathode", w: 30 }, { h: "Anode", w: 20 }, { h: "Settings", w: 44 }, { h: "Limits, mA", w: 24 }, { h: "Sensed pair", w: 20 }], rows: Object.entries(k.active.hemispheres || {}).map(([side, q]) => {
        const role = (r) => (q.electrodes || []).filter((e) => e.polarity === r).map((e) => e.contact).join(" ") || "–";
        return [{ t: side, font: "medium" }, role("Negative"), role("Positive"), `${num(q.total_ma, 1)} mA, ${num(q.pw_us, 0)} µs, ${num(q.rate_hz, 0)} Hz`, `${num(q.lower_ma, 1)} to ${num(q.upper_ma, 1)}`, q.sensing_pair || "–"];
      }) });
      d.table({ title: "What was analyzed", name: "analyses", cols: [{ h: "No.", w: 8 }, { h: "Analysis", w: 42 }, { h: "State", w: 24 }, { h: "Result", w: 82 }], rows: all.filter((r) => r.id !== "summary").map((r) => {
        const why = r.ready(k), on = why === true, color = on ? C.ink : C.muted;
        return [{ t: r.no, font: "mono", color: C.muted }, { t: r.title, font: on ? "medium" : "sans", color }, { t: on ? "Reported" : "Not reported", color }, { t: on ? r.headline?.(k) || "" : why, color }];
      }) });
      d.limits([(k.best || k.calm) && SHORT, k.best && "The highest utility depends on the weights chosen for beta, FTG and energy. The game theory report gives them.", RESEARCH]);
    },
  },
  // ------------------------------------------------------------------------------------------------------------
  {
    id: "therapy", title: "Leads and therapy", subtitle: "The implanted leads, their impedances and the programmed therapy groups",
    ready: (k) => (Object.keys(k.p.leads || {}).length || k.groups.length ? true : "The recording names no lead and no therapy group."),
    headline: (k) => [Object.values(k.p.leads || {}).map((l) => `${l.hemisphere} ${words(l.model).replace("Lead b", "B")}`).join(", "), k.groups.length && plural(k.groups.length, "therapy group")].filter(Boolean).join("; "),
    build(d, k) {
      const leads = Object.entries(k.p.leads || {}), imp = k.p.impedances || {}, mono = (side) => Object.entries(imp[side]?.monopolar || {}).filter(([, v]) => v > 0).sort(([a], [b]) => a.localeCompare(b));
      const range = (side) => { const v = mono(side).map((q) => q[1]); return v.length ? [Math.min(...v), Math.max(...v)] : null; };
      d.stats([
        ...leads.map(([side, l]) => ({ label: `${side} lead`, value: String(l.model || "Unknown").replace(/^LEAD_/, ""), note: [l.target, l.directional ? "8, directional" : "4 rings"].filter(Boolean).join(", ") })),
        ...leads.filter(([side]) => range(side)).map(([side]) => ({ label: `${side}, monopolar impedance`, value: range(side).map((v) => num(v / 1000, 1)).join(" to "), unit: "kΩ", note: plural(mono(side).length, "contact") })),
      ]);
      if (leads.length) {
        const art = { title: "Leads and contacts", caption: `${k.active ? "Orange contacts are the cathodes of the group in use, and brackets mark the pair it senses. " : ""}Impedances are monopolar, for segments in the order a, b, c.`, h: 72, draw: (s, w, h) => leads.forEach(([side, l], i) => {
          s.text(`${side}${l.target ? `, ${l.target}` : ""}`, i * (w / leads.length), 3.4, { size: 8, font: "medium" });
          leadArt(s, i * (w / leads.length) + 14, 8, h - 10, l, { program: k.active?.hemispheres?.[side], ohm: imp[side]?.monopolar });
        }) };
        d.figure(art);
      }
      const measured = leads.filter(([side]) => mono(side).length);
      if (measured.length) d.figureRow(measured.map(([side]) => ({ title: `Monopolar impedance, ${side.toLowerCase()}`, caption: "Each contact against the case.", ...bars(mono(side).map(([c, v]) => ({ label: c, value: v / 1000, text: `${num(v / 1000, 2)}` })), { max: Math.max(...measured.flatMap(([q]) => mono(q).map((r) => r[1] / 1000))), labelW: 10, axis: "kΩ" }) })));
      d.table({ title: "Leads", name: "leads", cols: [{ h: "Side", w: 16 }, { h: "Lead", w: 34 }, { h: "Target", w: 20 }, { h: "Contacts", w: 26 }, { h: "Monopolar impedance", w: 50 }], rows: leads.map(([side, l]) => [{ t: side, font: "medium" }, l.model || "–", l.target || "–", l.directional ? "8, directional" : "4 rings", range(side) ? `${range(side).join("–")} Ω (${plural(mono(side).length, "contact")})` : "–"]) });
      d.data("impedances", ["Side", "Type", "Contacts", "Ohm"], leads.flatMap(([side]) => [...mono(side).map(([c, v]) => [side, "Monopolar", c, String(v)]), ...(imp[side]?.bipolar || []).map((q) => [side, "Bipolar", q.pair, String(q.ohm)])]));
      const hem = (q) => (q ? { t: `${num(q.total_ma, 1)} mA, ${num(q.pw_us, 0)} µs, ${num(q.rate_hz, 0)} Hz`, sub: `Senses ${q.sensing_pair || "no pair"}` } : "–");
      d.table({ title: "Therapy groups", name: "therapy_groups", cols: [{ h: "Stage", w: 18 }, { h: "Group", w: 22 }, { h: "Status", w: 22 }, { h: "Rate, Hz", w: 18, ...right }, { h: "Left", w: 46 }, { h: "Right", w: 46 }], rows: k.groups.map((g) => [g.stage, words(g.group_id), g.active ? { t: "In use", font: "medium", color: C.link } : { t: "Not in use", color: C.muted }, num(g.rate_hz, 1), hem(g.hemispheres?.Left), hem(g.hemispheres?.Right)]) });
      d.limits(["Leads, contacts and settings are given as the device reports them. FixelField does not check them against images or the implant record.", measured.length > 0 && "Impedances are the values stored in this session. They change over time."]);
      d.sources([SOURCES.percept]);
    },
  },
  // ------------------------------------------------------------------------------------------------------------
  {
    id: "survey", title: "Directional survey", subtitle: "The survey spectrum of every contact pair, as measured by the device",
    ready: (k) => (k.montage.length ? true : "The recording holds no survey."),
    headline: (k) => uniq(k.montage.map((m) => m.hemisphere)).map((side) => { const b = strongest(k, side); return b ? `${side}: largest peak ${num(b.peak_uv, 1)} µV at ${b.pair}` : ""; }).filter(Boolean).join("; "),
    build(d, k) {
      const sides = uniq(k.montage.map((m) => m.hemisphere)), flagged = k.montage.filter(dirty);
      d.stats(sides.flatMap((side) => { const b = strongest(k, side); return b ? [{ label: `${side}, largest peak`, value: num(b.peak_uv, 1), unit: "µV", note: `Pair ${b.pair}` }, { label: `${side}, its frequency`, value: num(b.peak_hz, 1), unit: "Hz", note: `${plural(k.montage.filter((m) => m.hemisphere === side).length, "pair")} measured` }] : []; }));
      d.p(`The device measured each pair without streaming and stored its spectrum {{thenaisie2021}}. The peaks below are the ones that the device marked.${flagged.length ? ` **It flagged an artifact in ${plural(flagged.length, "pair")}: ${list(flagged.map((m) => `${m.hemisphere.toLowerCase()} ${m.pair}`))}.**` : ""}`);
      const kinds = [["ring", "Between levels"], ["segment", "Between segments"]].filter(([q]) => k.montage.some((m) => m.kind === q)), top = Math.max(...k.montage.flatMap((m) => m.mag_uv)) * 1.05;
      const panels = kinds.map(([kind, name]) => row(sides.map((side) => {
        const own = k.montage.filter((m) => m.hemisphere === side && m.kind === kind), lead = maxBy(own.filter((m) => !dirty(m)), (m) => m.peak_uv);
        return plot([...own.filter((m) => m !== lead).map((m) => ({ color: "#b4b4ba", width: 0.3, pts: m.freqs.map((f, i) => [f, m.mag_uv[i]]) })), ...(lead ? [{ color: C.accent, width: 0.6, pts: lead.freqs.map((f, i) => [f, lead.mag_uv[i]]) }] : [])], { x: [0, 60], y: [0, top], xLabel: "Hz", yLabel: "µV", tag: `${side}, ${name.toLowerCase()}`, h: 46, key: false, bands: [[13, 30, "beta", "Beta"]] });
      })));
      d.figure({ title: "Survey spectra", caption: "One line per contact pair, up to 60 Hz. Orange is the pair with the largest peak in each panel.", ...stack(panels) });
      const most = Math.max(...k.montage.map((m) => m.peak_uv));
      d.figureRow(sides.map((side) => ({ title: `Largest peak by pair, ${side.toLowerCase()}`, caption: "Sorted by size. Pairs with an artifact have no bar.", ...bars(k.montage.filter((m) => m.hemisphere === side).sort((a, b) => (dirty(a) ? 1 : dirty(b) ? -1 : b.peak_uv - a.peak_uv)).map((m, i) => ({ label: m.pair, value: dirty(m) ? 0 : m.peak_uv, text: dirty(m) ? "artifact" : num(m.peak_uv, 1), color: i ? undefined : C.accent })), { max: most, labelW: 16, rowH: 5, axis: "µV" }) })));
      d.table({ title: "Contact pairs", name: "survey_pairs", cols: [{ h: "Side", w: 16 }, { h: "Pair", w: 18 }, { h: "Between", w: 22 }, { h: "Peak, Hz", w: 20, ...right }, { h: "Peak, µV", w: 20, ...right }, { h: "Beta, dB", w: 20, ...right }, { h: "FTG, dB", w: 20, ...right }, { h: "Quality", w: 28 }], rows: [...k.montage].sort((a, b) => a.hemisphere.localeCompare(b.hemisphere) || a.kind.localeCompare(b.kind) || a.pair.localeCompare(b.pair)).map((m) => [m.hemisphere, { t: m.pair, font: "medium" }, m.kind === "ring" ? "Levels" : "Segments", num(m.peak_hz, 2), num(m.peak_uv, 2), num(m.band_stats?.beta_db, 2), num(m.band_stats?.ftg_db, 2), dirty(m) ? { t: "Artifact flagged", color: C.link } : { t: "No artifact", color: C.muted }]) });
      d.limits(["The survey is a short snapshot of each pair. A larger peak can come from distance and contact size as well as from the source.", "Beta and FTG are mean power in their bands, from the squared magnitude that the device stores. They are not comparable in level with the spectra of streamed recordings.", "FTG is read around half the stimulation rate. Without stimulation there is no entrained gamma to find there."]);
      d.sources([SOURCES.percept, SOURCES.biomarkers]);
    },
  },
  // ------------------------------------------------------------------------------------------------------------
  {
    id: "beta-gamma", title: "Beta and entrained gamma", subtitle: "Spectra of every recording, and how beta and gamma follow the stimulation amplitude",
    ready: (k) => (k.recordings.length ? true : "The recording holds no time-domain signal."),
    headline: (k) => `${plural(k.recordings.length, "recording")}${k.streams.length ? `, ${k.streams.length} with stimulation changes` : ""}`,
    build(d, k) {
      const S = k.streams, series = armSeries(k.arms), sweep = isSweep(series), rates = uniq(S.map((r) => r.stim_rate_hz)).filter(Number.isFinite).sort((a, b) => a - b), top = Math.max(0, ...S.map((r) => r.amp_range_ma?.[1] || 0));
      d.stats([
        { label: "Recordings", value: String(k.recordings.length), note: `${S.length} streaming, ${k.surveys.length} survey` },
        S.length > 0 && { label: "Streamed signal", value: num(S.reduce((a, r) => a + r.duration_s, 0) / 60, 1), unit: "min", note: `At ${list(uniq(S.map((r) => num(r.fs_hz, 0))))} samples per second` },
        rates.length > 0 && { label: "Stimulation rates", value: rates.map((v) => num(v, 0)).join(", "), unit: "Hz", note: `FTG at ${list(rates.map((v) => num(v / 2, 1)))} Hz` },
        top > 0 && { label: "Largest amplitude", value: num(top, 1), unit: "mA", note: "Reached while streaming" },
      ]);
      d.p("Beta is 13 to 30 Hz and marks motor impairment in Parkinson's disease {{kuhn2006 kuhn2009 neumann2016}}. Finely tuned gamma, or FTG, is a narrow gamma rhythm linked to dyskinesia {{swann2016}}. Stimulation can entrain it at half the stimulation rate {{wiest2021 olaru2024}}, which is where it is read here. Power comes from Welch spectra {{welch1967}}.");
      if (sweep) {
        const beta = byAmplitude(series, (q) => q.arms.map((a) => [a.amp, a.beta_supp_mean, a.beta_supp_sd]), { yLabel: "Beta suppression, dB", zero: true, h: 46 });
        const gamma = byAmplitude(series, (q) => q.arms.map((a) => [a.amp, a.ftg_db_mean, a.ftg_db_sd]), { yLabel: "FTG above its neighbors, dB", zero: true, h: 46 });
        d.h2("Change with amplitude", 90);
        d.figure({ title: "Beta suppression by amplitude", caption: "Drop in power around the beta peak compared with 0 mA in the same recording. Higher means more suppression. Lines give one standard deviation over 2 s windows.", ...beta });
        d.figure({ title: "Entrained gamma by amplitude", caption: "Power around half the stimulation rate compared with the frequencies next to it. Lines give one standard deviation over 2 s windows.", ...gamma });
      }
      if (S.length) {
        d.h2("Streamed recordings", 66).p(`Each figure shows the spectrogram${top > 0 ? ", with the amplitude above it in orange," : ""} and the mean spectrum of the whole recording. Dashed lines mark the beta band and, in orange, half the stimulation rate.`);
        for (const r of S) d.figure({ title: r.label.replace(/ · /g, ", "), caption: `${num(r.duration_s, 1)} s. Beta peak ${num(r.band_stats.beta_peak_hz, 1)} Hz, beta ${num(r.band_stats.beta_db, 2)} dB, FTG ${num(r.band_stats.ftg_db, 2)} dB.`, ...row([r.spectrogram?.t?.length ? spectrogram(r, { h: 42, share: 1.5 }) : null, spectrum(r)]) });
      }
      const cols = [{ h: "Side", w: 13 }, { h: "Pair", w: 14 }, { h: "Rate, Hz", w: 15, ...right }, { h: "Length, s", w: 16, ...right }, { h: "RMS, µV", w: 15, ...right }, { h: "Beta, dB", w: 16, ...right }, { h: "Beta peak, Hz", w: 18, ...right }, { h: "FTG, dB", w: 16, ...right }, { h: "FTG peak, Hz", w: 18, ...right }, { h: "FTG − beta, dB", w: 20, ...right }];
      const line = (r) => [r.hemisphere, { t: r.pair, font: "medium" }, num(r.stim_rate_hz, 1), num(r.duration_s, 1), num(r.rms_uv, 2), num(r.band_stats.beta_db, 2), num(r.band_stats.beta_peak_hz, 1), num(r.band_stats.ftg_db, 2), num(r.band_stats.ftg_peak_hz, 1), num(r.band_stats.ftg_beta_db_diff, 2)];
      d.table({ title: "Streamed recordings", name: "streamed_recordings", cols, rows: S.map(line) });
      d.table({ title: "Survey recordings", name: "survey_recordings", cols, rows: k.surveys.map(line) });
      d.data("amplitude_steps", ["Recording", "Amplitude, mA", "Length, s", "Windows", "Beta, dB", "FTG, dB", "FTG − beta, dB"], S.flatMap((r) => (r.amp_steps || []).map((a) => [r.label, num(a.amp_ma, 2), num(a.dur_s, 1), String(a.n_win), num(a.beta_db, 2), num(a.ftg_db, 2), num(a.ftg_beta_db_diff, 2)])));
      d.limits([
        "Power is a mean over the whole recording in the tables, across all amplitudes. The figures by amplitude separate the steps.",
        k.surveys.length > 0 && "Survey recordings were made with stimulation off. The rate in their row only sets where FTG is read.",
        "Movement, speech and the stimulation itself can add power at these frequencies. The recording does not say what the person was doing.", sweep && SHORT,
      ]);
      d.sources([SOURCES.biomarkers, SOURCES.spectra]);
    },
  },
  // ------------------------------------------------------------------------------------------------------------
  {
    id: "trend", title: "Trend at home", subtitle: "Band power and stimulation that the device logged between visits",
    ready: (k) => (k.trends.length ? true : "The recording holds no trend from home."),
    headline: (k) => k.trends.map((t) => `${t.hemisphere}: ${plural(t.n_days, "day")}, ${t.n_total_points} points`).join("; "),
    build(d, k) {
      d.stats(k.trends.flatMap((t) => [{ label: `${t.hemisphere}, points logged`, value: String(t.n_total_points), note: `Over ${plural(t.n_days, "day")}` }, { label: `${t.hemisphere}, first to last`, value: dateOf(t.timestamps[0]).replace(/ \d{4}$/, ""), note: `to ${dateOf(t.timestamps.at(-1))}` }]));
      d.p("Between visits the device stores the mean power in one band that was chosen when it was programmed, together with the amplitude {{thenaisie2021}}. Power is in the device's own units, so it can be compared over time on one side but not between sides.");
      for (const t of k.trends) {
        const start = Date.parse(t.timestamps[0]), days = t.timestamps.map((q) => (Date.parse(q) - start) / 864e5), end = Math.max(days.at(-1), 0.1);
        const line = (v) => days.flatMap((x, i) => (i && x - days[i - 1] > 0.125 ? [[x, NaN], [x, v[i]]] : [[x, v[i]]])), thin = t.lfp.length < t.n_total_points ? ` ${t.lfp.length} of ${t.n_total_points} points are drawn.` : "";
        d.figure({ title: `Trend, ${t.hemisphere.toLowerCase()}`, caption: `Top, logged band power. Bottom, stimulation amplitude. Lines break where nothing was logged for three hours.${thin}`, ...stack([
          plot([{ color: C.ink, width: 0.35, pts: line(t.lfp) }], { x: [0, end], y: [0, Math.max(...t.lfp) * 1.05], yLabel: "Band power, device units", h: 46, pad: 12 }),
          plot([{ color: C.accent, width: 0.45, pts: line(t.ma) }], { x: [0, end], y: [0, Math.max(...t.ma, 0.5) * 1.15], yLabel: "Amplitude, mA", xLabel: "Days since the first point", h: 28, yt: 2, pad: 12 }),
        ], 2) });
      }
      d.data("trend_points", ["Side", "Time", "Band power", "Amplitude, mA"], k.trends.flatMap((t) => t.timestamps.map((q, i) => [t.hemisphere, q, String(t.lfp[i]), String(t.ma[i])])));
      d.limits(["The device logs one mean value every few minutes. Short bursts do not show.", "Sleep, medication and activity all change this power, and the log does not record them.", "Single very high values are often movement or other artifacts."]);
      d.sources([SOURCES.percept]);
    },
  },
  // ------------------------------------------------------------------------------------------------------------
  {
    id: "game", title: "Game theory", subtitle: "Which sensing pair, rate and amplitude score best when beta, gamma and energy are weighed together",
    ready: (k) => chosen(k, "arms"),
    headline: (k) => k.sides.map((h) => maxBy(k.arms.filter((a) => a.hemisphere === h), (a) => a.U)).filter(Boolean).map((a) => `${a.hemisphere}: ${setting(a)}, U ${num(a.U, 2)}`).join("; "),
    build(d, k) {
      const w = k.weights, sides = k.sides.filter((h) => k.arms.some((a) => a.hemisphere === h)), ranked = (h) => k.arms.filter((a) => a.hemisphere === h).sort((a, b) => b.U - a.U), series = armSeries(k.arms);
      d.stats(sides.flatMap((h) => { const a = ranked(h)[0]; return [{ label: `${h}, highest utility`, value: num(a.U, 2), note: setting(a) }, { label: `${h}, beta suppression`, value: num(a.beta_supp_mean, 1), unit: "dB", note: `FTG ${signed(a.ftg_db_mean, 1)} dB, ${plural(a.n, "window")}` }]; }));
      d.p(`Every pair, rate and amplitude that was recorded is one option, called an arm. Its utility is U = ${num(w.wb, 1)} × beta suppression − ${num(w.wf, 1)} × FTG above ${num(w.tau, 1)} dB − ${num(w.we, 1)} × 6 × energy, where energy is the square of the amplitude relative to the largest one on that side. These are the default weights of the app. The same arms feed its bandits {{thompson1933 auer2002 li2010 sui2015}}, minimax and mixed Nash {{vonneumann1944 nash1951}}, Nash bargaining {{nash1950}} and Stackelberg {{stackelberg1934}} views.`);
      if (isSweep(series)) d.figure({ title: "Utility by amplitude", caption: "Each point is one arm. Higher is better under the default weights.", ...byAmplitude(series, (q) => q.arms.map((a) => [a.amp, a.U]), { yLabel: "Utility U", zero: true, h: 50 }) });
      else d.figureRow(sides.map((h) => ({ title: `Utility by arm, ${h.toLowerCase()}`, caption: "The highest eight.", ...bars(ranked(h).slice(0, 8).map((a, i) => ({ label: a.pair, value: a.U, text: num(a.U, 2), color: i ? undefined : C.accent })), { labelW: 18 }) })));
      const fits = sides.map((h) => { const a = ranked(h)[0]; return { a, fit: k.fits.find((f) => f.hemisphere === h && f.pair === a.pair && f.stim_hz === a.stim_hz) }; }).filter((q) => q.fit);
      if (fits.length) {
        const curve = (f, key, color, name) => ({ name, color, width: 0.6, pts: f.grid.map((x, i) => [x, f[key][i]]), band: f.grid.map((x, i) => [x, f[`${key}_lo`][i], f[`${key}_hi`][i]]) });
        const all = fits.flatMap(({ fit: f }) => [...f.beta_hi, ...f.beta_lo, ...f.ftg_hi, ...f.ftg_lo]);
        d.figure({ title: "Fitted dose response of the best series", caption: "The series that holds the best arm on each side. The Stackelberg view searches these curves for its amplitude. Shading runs from the 10th to the 90th bootstrap percentile.", ...row(fits.map(({ fit: f }) => plot([curve(f, "beta", C.ink, "Beta suppression"), curve(f, "ftg", C.accent, "FTG")], { x: [0, f.grid.at(-1)], y: span(all, { zero: true }), xLabel: "Amplitude, mA", yLabel: "dB", tag: `${f.hemisphere} ${seriesName(f)}`, h: 50 }))) });
      }
      const cols = [{ h: "Side", w: 13 }, { h: "Rank", w: 16, ...right }, { h: "Pair", w: 15 }, { h: "Rate, Hz", w: 15, ...right }, { h: "Amplitude, mA", w: 23, ...right }, { h: "Windows", w: 16, ...right }, { h: "Beta suppression, dB", w: 28, ...right }, { h: "FTG, dB", w: 24, ...right }, { h: "Energy", w: 14, ...right }, { h: "Utility", w: 15, ...right }];
      const line = (a, i) => [a.hemisphere, String(i + 1), { t: a.pair, font: "medium" }, num(a.stim_hz, 0), num(a.amp, 2), String(a.n), `${signed(a.beta_supp_mean, 2)} ± ${num(a.beta_supp_sd, 2)}`, `${signed(a.ftg_db_mean, 2)} ± ${num(a.ftg_db_sd, 2)}`, num(a.energy, 3), { t: num(a.U, 3), font: "medium" }];
      d.table({ title: "Highest arms on each side", name: "best_arms", cols, rows: sides.flatMap((h) => ranked(h).slice(0, 8).map(line)) });
      d.data("all_arms", cols.map((c) => c.h), sides.flatMap((h) => ranked(h).map(line).map((r) => r.map((c) => (typeof c === "object" ? c.t : c)))));
      d.limits(["The ranking changes with the weights. They are settings of the app and not clinical thresholds.", "Beta suppression is measured against 0 mA in the same recording. Without such a stretch the median of that side is used.", k.arms.some((a) => a.n < 5) && "Arms with fewer than five windows can rank high by chance. Look at the number of windows first.", RESEARCH]);
      d.sources([SOURCES.game, SOURCES.spectra]);
    },
  },
  // ------------------------------------------------------------------------------------------------------------
  {
    id: "risk", title: "Tail risk", subtitle: "How often and how far beta and gamma rise above their level without stimulation",
    ready: (k) => chosen(k, "risk"),
    headline: (k) => (k.calm ? `Lowest beta CVaR99 ${num(k.calm.CVaR99, 2)}, ${k.calm.hemisphere.toLowerCase()} ${setting(k.calm)}` : "Fitted for every series"),
    build(d, k) {
      const sides = k.sides.filter((h) => k.risk.some((s) => s.hemisphere === h)), arms = (s, t = "beta") => s.targets?.[t]?.arms || [], series = k.risk.map((s) => ({ ...s, arms: arms(s) })), main = sides.map((h) => maxBy(k.risk.filter((s) => s.hemisphere === h), (s) => arms(s).length)), models = k.risk.flatMap((s) => ["beta", "ftg"].filter((t) => s.targets?.[t]).map((t) => ({ s, t, m: s.targets[t] })));
      const name = (t) => (t === "ftg" ? "FTG" : "Beta");
      d.stats(sides.flatMap((h) => { const a = maxBy(k.tails.filter((q) => q.hemisphere === h), (q) => -q.CVaR99); return a ? [{ label: `${h}, lowest beta CVaR99`, value: num(a.CVaR99, 2), note: `${setting(a)}, ${num(a.seconds, 1)} s` }] : []; }).concat(k.backtest.length ? [{ label: "VaR backtests passed", value: `${k.backtest.filter((b) => b.kupiec_p >= 0.05).length} of ${k.backtest.length}`, note: "Kupiec p of 0.05 or more" }] : []));
      d.p("The envelope of each band is divided by its median at 0 mA, so 1 is the usual level without stimulation. The red line u is the 90th percentile at 0 mA. VaR99 is the level exceeded 1% of the time and CVaR99 is the mean beyond it {{rockafellar2000}}. Values above the red line are grouped into clusters {{ferro2003}} and fitted with a generalized Pareto distribution {{pickands1975 balkema1974 hosking1987}}. Block maxima follow a generalized extreme value distribution {{coles2001}}.");
      if (isSweep(series)) d.figure({ title: "Beta tail by amplitude", caption: "CVaR99 of the beta envelope. Lower means milder extremes, and 1 is the median at 0 mA.", ...byAmplitude(series, (q) => q.arms.map((a) => [a.amp, a.CVaR99]), { yLabel: "CVaR99, relative to 0 mA", zero: true, h: 50 }) });
      const grid = k.p.risk.spec?.T_grid || [], fit = main.map((s) => ({ s, m: s.targets.beta })).filter((q) => q.m?.lam_grid?.length && isSweep([{ arms: q.m.arms }]));
      if (fit.length) d.figure({ title: "Rate of beta breaches by amplitude", caption: "Clusters above the red line per second for the same series. Points are counted, the line is the Poisson fit, and shading is its band.", ...row(fit.map(({ s, m }) => plot([{ name: "Poisson fit", color: C.accent, width: 0.6, pts: m.lam_grid.map((x, i) => [x, m.lam_mid[i]]), band: m.lam_grid.map((x, i) => [x, m.lam_lo[i], m.lam_hi[i]]) }, { name: "Counted", color: C.ink, points: true, pts: m.arms.map((a) => [a.amp, a.rate]) }], { x: [-0.04 * m.lam_grid.at(-1), m.lam_grid.at(-1) * 1.04], y: [0, Math.max(...m.lam_hi, ...m.arms.map((a) => a.rate)) * 1.06], xLabel: "Amplitude, mA", yLabel: "Clusters per second", tag: `${s.hemisphere} ${seriesName(s)}`, h: 50 }))) });
      const traces = main.filter((s) => s.targets?.beta?.env_trace?.t?.length);
      if (traces.length) d.figure({ title: "Beta envelope over the longest series", caption: "Mean envelope of the series with the most amplitudes on each side, and its red line. The amplitude is drawn below.", ...stack(traces.map((s) => {
        const e = s.targets.beta.env_trace, x = [0, e.dur_s];
        return stack([plot([{ color: C.ink, width: 0.35, pts: e.t.map((t, i) => [t, e.z[i]]) }], { x, y: [0, Math.max(...e.z, s.targets.beta.u) * 1.08], yLabel: "Relative to 0 mA", tag: `${s.hemisphere} ${seriesName(s)}`, h: 36, rule: { v: s.targets.beta.u, label: `u ${num(s.targets.beta.u, 2)}` } }), plot([{ color: C.accent, width: 0.45, pts: e.t.map((t, i) => [t, e.amp[i]]) }], { x, y: [0, Math.max(...e.amp, 0.5) * 1.15], yLabel: "mA", xLabel: "Seconds", h: 22, yt: 2 })], 0);
      })) });
      const back = main.map((s) => ({ s, m: s.targets.beta })).filter((q) => q.m?.rl0?.length && grid.length);
      if (back.length) d.figure({ title: "Return level of beta at 0 mA", caption: "The level expected to be passed once in the time given, with its bootstrap band.", ...row(back.map(({ s, m }) => plot([{ color: C.ink, width: 0.6, pts: grid.map((T, i) => [Math.log10(T), m.rl0[i]]), band: grid.map((T, i) => [Math.log10(T), m.rl0_lo[i], m.rl0_hi[i]]) }], { x: [Math.log10(grid[0]), Math.log10(grid.at(-1))], xAt: [0, 1, 2, 3, 4].filter((v) => v >= Math.log10(grid[0]) && v <= Math.log10(grid.at(-1))), xText: (v) => String(10 ** v), y: span([...m.rl0_lo, ...m.rl0_hi]), xLabel: "Seconds, log scale", yLabel: "Relative to 0 mA", tag: `${s.hemisphere} ${seriesName(s)}`, h: 46 }))) });
      d.table({ title: "Fitted models", name: "tail_models", cols: [{ h: "Side", w: 13 }, { h: "Series", w: 26 }, { h: "Band", w: 14 }, { h: "Red line u", w: 16, ...right }, { h: "GPD ξ", w: 15, ...right }, { h: "GPD σ", w: 15, ...right }, { h: "Rate at 0 mA, 1/s", w: 20, ...right }, { h: "Extremal index", w: 18, ...right }, { h: "GEV ξ", w: 15, ...right }, { h: "Rate slope, 1/mA", w: 20, ...right }], rows: models.map(({ s, t, m }) => [s.hemisphere, seriesName(s), name(t), num(m.u, 3), num(m.xi0, 3), num(m.sigma0, 3), num(m.lam0, 3), num(m.theta0, 3), num(m.gev_xi, 3), num(m.rate?.[1], 3)]) });
      if (k.backtest.length) {
        const levels = uniq(k.backtest.map((b) => b.alpha)).sort(), methods = uniq(k.backtest.map((b) => b.method)), heads = levels.flatMap((a) => methods.map((q) => ({ a, q }))), rows = new Map();
        for (const b of k.backtest) { const id = `${b.hemisphere}|${b.series}|${b.target}`; if (!rows.has(id)) rows.set(id, []); rows.get(id).push(b); }
        d.table({ title: "Kupiec backtest of VaR", name: "var_backtest", cols: [{ h: "Side", w: 13 }, { h: "Series", w: 26 }, { h: "Band", w: 14 }, ...heads.map(({ a, q }) => ({ h: `${q}, ${num(100 * a, 0)}%`, w: 28, ...right }))], rows: [...rows.values()].map((r) => [r[0].hemisphere, seriesName(r[0]), name(r[0].target), ...heads.map(({ a, q }) => { const b = r.find((x) => x.alpha === a && x.method === q); return b ? { t: `${b.breaches} / ${num(b.expected, 1)}`, sub: fail(b.kupiec_p), font: b.kupiec_p >= 0.05 ? "medium" : "sans" } : "–"; })]) });
        d.p("Each cell gives the breaches found and the breaches expected in the second half of the series, after a fit on the first half {{kupiec1995}}. Tests that passed are in bolder type.");
      }
      d.data("tail_by_amplitude", ["Side", "Series", "Band", "Amplitude, mA", "Seconds", "VaR95", "VaR99", "CVaR95", "CVaR99", "EVT VaR99.9", "Clusters", "Clusters per second"], models.flatMap(({ s, t, m }) => m.arms.map((a) => [s.hemisphere, seriesName(s), name(t), num(a.amp, 2), num(a.seconds, 2), num(a.VaR95, 4), num(a.VaR99, 4), num(a.CVaR95, 4), num(a.CVaR99, 4), num(a.EVT_VaR999, 4), String(a.clusters), num(a.rate, 4)])));
      d.limits([
        SHORT,
        models.some(({ m }) => m.rate?.[1] <= -7.999) && `A rate slope of ${minus("-8.000")} is the limit of the fit. It means that breaches stopped once stimulation started, and not that the slope was measured.`,
        models.some(({ m }) => Math.abs(m.xi0) >= 0.7499) && `A GPD ξ of ${minus("-0.750")} or 0.750 is also a limit of the fit, so the shape of that tail is uncertain.`,
        k.backtest.length > 0 && "The backtest treats neighboring samples as independent, which an envelope is not, and the two halves of a series often differ in amplitude. Most failed tests should be read in that light.",
      ]);
      d.sources([SOURCES.risk, SOURCES.spectra]);
    },
  },
  // ------------------------------------------------------------------------------------------------------------
  {
    id: "options", title: "Option pricing", subtitle: "What it could be worth to adapt the stimulation instead of leaving it fixed",
    ready: (k) => chosen(k, "options"),
    headline: (k) => k.sides.map((h) => maxBy(k.priced.filter((a) => a.hemisphere === h), (a) => a.adaptivity_premium)).filter(Boolean).map((a) => `${a.hemisphere}: largest value of adapting ${num(a.adaptivity_premium, 4)}, ${setting(a)}`).join("; "),
    build(d, k) {
      const sides = k.sides.filter((h) => k.priced.some((a) => a.hemisphere === h)), series = k.options, sweep = isSweep(series), T = k.p.options?.default_params?.T;
      d.stats(sides.flatMap((h) => { const own = k.priced.filter((a) => a.hemisphere === h), a = maxBy(own, (q) => q.adaptivity_premium); return [{ label: `${h}, largest value of adapting`, value: num(a.adaptivity_premium, 4), note: setting(a) }, { label: `${h}, half-life of beta there`, value: num(a.b_halflife_ms, 0), unit: "ms", note: `${plural(a.b_n, "sample")} at 20 ms` }]; }));
      d.p(`The beta envelope is treated like a price that returns to its mean {{uhlenbeck1930}}. A call then pays when beta rises above a burst level, and its value is the expected excess${Number.isFinite(T) ? ` ${num(T, 2)} s ahead` : ""} {{black1976}}. An option that may be used at any moment is worth more than one with a fixed time {{nelson1990 dixit1994}}. That difference is the value of adapting, in the sense of stimulation that reacts to beta {{little2013}}. Values are relative to the envelope at 0 mA and are not money.`);
      if (sweep) {
        d.figure({ title: "Value of adapting by amplitude", caption: "American minus European value of the beta call. Higher means more to gain from reacting to bursts.", ...byAmplitude(series, (q) => q.arms.map((a) => [a.amp, a.adaptivity_premium]), { yLabel: "American − European", zero: true, h: 50 }) });
        d.figure({ title: "Half-life of beta by amplitude", caption: "Time in which half of a deviation of the log envelope is gone.", ...byAmplitude(series, (q) => q.arms.map((a) => [a.amp, a.b_halflife_ms]), { yLabel: "Milliseconds", zero: true, h: 50 }) });
      }
      const main = sides.map((h) => maxBy(series.filter((s) => s.hemisphere === h), (s) => s.arms.length)), top = Math.max(...main.flatMap((s) => s.arms.flatMap((a) => [a.prem_call, a.emp_call])));
      d.figureRow(main.map((s) => ({ title: `Model against recording, ${s.hemisphere.toLowerCase()}`, caption: `Value of the beta call for ${seriesName(s)}.`, ...dots(s.arms.map((a) => ({ label: sweep ? `${num(a.amp, 1)} mA` : a.pair, points: [{ v: a.emp_call, color: C.ink, hollow: true }, { v: a.prem_call, color: C.accent }] })), { max: top * 1.05, labelW: 16, room: 3, key: [["Black-76", C.accent, "dot"], ["In the recording", C.ink, "ring"]] }) })));
      d.table({ title: "Beta option values", name: "option_values", cols: [{ h: "Side", w: 13 }, { h: "Series", w: 25 }, { h: "Amplitude, mA", w: 18, ...right }, { h: "Mean θ", w: 15, ...right }, { h: "Return κ, 1/s", w: 16, ...right }, { h: "Half-life, ms", w: 16, ...right }, { h: "Black-76 call", w: 18, ...right }, { h: "Realized call", w: 17, ...right }, { h: "American", w: 17, ...right }, { h: "Value of adapting", w: 19, ...right }], rows: series.flatMap((s) => s.arms.map((a) => [s.hemisphere, seriesName(s), num(a.amp, 2), num(a.b_theta, 3), num(a.b_kappa, 2), num(a.b_halflife_ms, 0), num(a.prem_call, 4), num(a.emp_call, 4), num(a.american, 4), { t: num(a.adaptivity_premium, 4), font: "medium" }])) });
      d.limits(["The value of adapting is a property of the model. It does not predict how a person would respond to adaptive stimulation.", "The model takes the log envelope as one process that returns to a single mean. Where the model and the recording differ in the figure above, that assumption does not hold well.", SHORT]);
      d.sources([SOURCES.options]);
    },
  },
  // ------------------------------------------------------------------------------------------------------------
  {
    id: "graphs", title: "Graph signal processing", subtitle: "Which amplitudes have similar spectra, and where the spectrum changes most",
    ready: (k) => (k.graphs.some((s) => s.default_measures?.n_nodes > 1) ? true : "The recording has too few amplitudes or pairs to compare."),
    headline: (k) => k.sides.map((h) => mainGraph(k, h)).filter(Boolean).map((s) => `${s.hemisphere} ${seriesName(s)}: ${s.kind === "amplitude_sweep" ? `change near ${num(s.default_measures.fiedler_breakpoint, 2)} mA` : `λ₂ ${num(s.default_measures.fiedler_value, 3)}`}`).join("; "),
    build(d, k) {
      const G = k.graphs.filter((s) => s.default_measures?.n_nodes > 1), main = k.sides.map((h) => mainGraph(k, h)).filter(Boolean), freqs = k.p.weave.freqs, sweep = G.some((s) => s.kind === "amplitude_sweep"), node = sweep ? "amplitude" : "sensing pair";
      d.stats(main.flatMap((s) => [{ label: `${s.hemisphere} ${seriesName(s)}`, value: num(s.default_measures.fiedler_value, 3), note: `Fiedler value λ₂, ${s.default_measures.n_nodes} nodes` }, s.kind === "amplitude_sweep" && { label: `${s.hemisphere}, breakpoint`, value: num(s.default_measures.fiedler_breakpoint, 2), unit: "mA", note: "Where the graph splits in two" }]));
      d.p(`Each ${node} is a node, and two nodes are linked more strongly when their log spectra are alike {{shuman2013 ortega2018}}. The Fiedler value λ₂ is small when the graph almost falls into two groups, and the breakpoint is where they part {{fiedler1973}}. Total variation (GTV) tells how much power changes between linked nodes, low-frequency energy (LGFE) how smooth the change is, and spectral entropy (GSE) how spread out it is. The similarity width σ is ${num(k.p.weave.default_params?.sigma ?? 2, 1)}, the default of the app.`);
      d.figure({ title: `Spectra by ${node}`, caption: `The ${sweep ? "series with the most amplitudes" : "sensing pairs"} on each side, one row per ${node}${sweep ? " in mA" : ""}. Darker means more power on a log scale. The orange line is half the stimulation rate.`, ...stack(main.map((s) => spectraMap(s, freqs, { h: 14 + 4.6 * s.X.length, tag: `${s.hemisphere} ${seriesName(s)}` }))) });
      const far = Math.max(...main.flatMap((s) => s.d2.flat())), size = Math.max(...main.map((s) => s.d2.length));
      if (size <= 16) d.figure({ title: "Distance between spectra", caption: `Squared distance between the log spectra of two ${node}s of the same series. Pale cells are alike.`, ...row(main.map((s) => matrix(s.node_labels, s.node_labels, (j, i) => (i === j ? { text: "" } : { value: s.d2[j][i] / far, text: num(s.d2[j][i], 0) }), { title: `${s.hemisphere} ${seriesName(s)}${sweep ? ", mA" : ""}`, labelW: 12 }))) });
      const top = Math.max(...G.map((s) => s.default_measures.fiedler_value));
      d.figureRow(uniq(G.map((s) => s.hemisphere)).map((h) => ({ title: `Fiedler value by series, ${h.toLowerCase()}`, caption: "Smaller means a clearer split.", ...dots(G.filter((s) => s.hemisphere === h).map((s) => ({ label: seriesName(s), points: [{ v: s.default_measures.fiedler_value, color: main.includes(s) ? C.accent : C.ink }], text: num(s.default_measures.fiedler_value, 3) })), { max: top * 1.05, labelW: 24 }) })));
      d.table({ title: "Graph measures", name: "graph_measures", cols: [{ h: "Side", w: 13 }, { h: "Series", w: 26 }, { h: "Nodes", w: 13, ...right }, { h: "Fiedler λ₂", w: 17, ...right }, { h: "Breakpoint, mA", w: 18, ...right }, { h: "GTV beta", w: 17, ...right }, { h: "GTV FTG", w: 17, ...right }, { h: "LGFE beta", w: 17, ...right }, { h: "GSE", w: 14, ...right }, { h: "Coherence", w: 18, ...right }], rows: G.map((s) => { const m = s.default_measures; return [s.hemisphere, seriesName(s), String(m.n_nodes), num(m.fiedler_value, 3), num(m.fiedler_breakpoint, 3), num(m.gtv_beta, 3), num(m.gtv_ftg, 3), num(m.lgfe_beta, 3), num(m.gse_all, 3), num(m.coherence, 3)]; }) });
      d.limits([G.some((s) => s.default_measures.n_nodes < 5) && "Series with only three or four nodes give very coarse graphs. Their breakpoint can only fall between the few amplitudes that were tested.", "The measures depend on σ. A wider similarity links more nodes and raises λ₂.", "Coherence here is the mean similarity of the spectra of neighboring nodes. It is not coherence between signals."]);
      d.sources([SOURCES.graphs, SOURCES.spectra]);
    },
  },
  // ------------------------------------------------------------------------------------------------------------
  {
    id: "methods", title: "Methods and references", subtitle: "How everything in this session was computed, with the papers behind each method",
    ready: () => true,
    headline: () => "Methods, papers and what is not reported",
    build(d, k, o, all) {
      const on = (id) => all.find((r) => r.id === id).ready(k) === true;
      d.p(`This report lists the methods used for this session. All of them run in FixelField's own engine, ffcore. Name both the paper and FixelField when you report results.`);
      d.sources([SOURCES.percept, SOURCES.biomarkers, SOURCES.spectra], "Recording and spectra");
      d.sources([on("game") && SOURCES.game, on("risk") && SOURCES.risk, on("options") && SOURCES.options, on("graphs") && SOURCES.graphs], "Analyses");
      const c = k.p.config || {}, w = k.weights, spec = k.p.game_theory?.window_spec || {};
      d.table({ title: "Settings used", name: "settings", cols: [{ h: "Setting", w: 80 }, { h: "Value", w: 94 }], rows: [
        c.beta_band && ["Beta band", `${num(c.beta_band[0], 0)} to ${num(c.beta_band[1], 0)} Hz`], Number.isFinite(c.ftg_half_bw_hz) && ["FTG band", `Half the stimulation rate ± ${num(c.ftg_half_bw_hz, 1)} Hz`],
        on("game") && spec.fs_hz && ["Windows for the utility", `${num(spec.win_samples / spec.fs_hz, 1)} s, every ${num(spec.hop_samples / spec.fs_hz, 1)} s, ${num(spec.settle_samples / spec.fs_hz, 1)} s left out after each change`],
        on("game") && ["Weights of the utility", `Beta ${num(w.wb, 1)}, FTG ${num(w.wf, 1)} above ${num(w.tau, 1)} dB, energy ${num(w.we, 1)}`],
        on("graphs") && ["Similarity width σ of the graphs", num(k.p.weave.default_params?.sigma ?? 2, 1)],
      ].filter(Boolean) });
      const missing = all.filter((r) => r.ready(k) !== true);
      if (missing.length) d.table({ title: "Not reported for this session", name: "not_reported", cols: [{ h: "Report", w: 60 }, { h: "Reason", w: 114 }], rows: missing.map((r) => [{ t: r.title, font: "medium" }, r.ready(k)]) });
      d.limits(["The reports use the default settings above. Changes made on the canvas, such as other weights or another FTG width, do not change them.", RESEARCH], "Before you cite this");
    },
  },
].map((r, i) => ({ ...r, no: String(i + 1).padStart(2, "0") }));

const dirty = (m) => Boolean(m.artifact) && !/NOT_PRESENT/i.test(m.artifact);
const strongest = (k, side) => maxBy(k.montage.filter((m) => m.hemisphere === side && !dirty(m) && m.peak_uv > 0), (m) => m.peak_uv);
const mainGraph = (k, side) => maxBy(k.graphs.filter((s) => s.hemisphere === side && s.default_measures?.n_nodes > 1), (s) => s.default_measures.n_nodes);
const spectrum = (r) => {
  const pts = r.psd.freqs.map((f, i) => [f, r.psd.db[i]]).filter((q) => q[0] >= 2 && q[0] <= 100);
  return plot([{ color: C.ink, width: 0.5, pts }], { x: [0, 100], y: spectrumSpan(pts.map((q) => q[1])), xLabel: "Hz", yLabel: "dB", h: 42, bands: [[...r.beta_band, "beta", "Beta"], [...r.ftg_band, "ftg", "FTG"]] });
};

/** Every report with whether it can be written: `ready` is true or the reason why not. */
export const reportList = (k) => REPORTS.map((r) => ({ id: r.id, no: r.no, title: r.title, ready: r.ready(k) }));

export function facts(k, o) {
  const m = k.p.metadata || {};
  return [["Case", o.caseLabel || "Unnamed case"], ["Session", dateOf(m.session_date) || "No date"], ["Report date", o.date], ["Data", [m.device_name, plural(k.recordings.length, "recording")].filter(Boolean).join(", ")]];
}

/** Writes one report. `o`: { caseLabel, date, names }. `refs`: Map of papers by key. */
export function buildReport(id, k, fonts, refs, o) {
  const r = REPORTS.find((q) => q.id === id);
  const write = (tight) => {
    const d = new ReportDoc(fonts, { id: r.id, no: r.no, title: r.title, subtitle: r.subtitle, caseLabel: o.caseLabel, date: o.date, facts: facts(k, o) }, refs, tight);
    r.build(d, k, o, REPORTS);
    return d.bibliography();
  };
  const d = write(1);
  if (d.pages.length === 1 || d.y > 110) return d;
  for (const t of [0.75, 0.5, 0.2]) { // a last page with only a few lines: try to close it
    const q = write(t);
    if (q.pages.length < d.pages.length) return q;
  }
  return d;
}
