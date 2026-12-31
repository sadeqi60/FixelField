//! Data Input Engine (port of `nr_ingest.py`).
//! Detects, verifies, normalizes, merges, and loads Percept session reports and Bravo titration JSONs.

use crate::dsp::round_n;
use crate::parser::{parse_percept_value, strip_enum};
use crate::FullStore;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

const MIN_TD_SAMPLES: usize = 1000;
const ASSUMED_FS_BRAVO: f64 = 250.0;

const PERCEPT_MARKERS: [&str; 14] = [
    "DeviceInformation",
    "LeadConfiguration",
    "Groups",
    "BrainSenseTimeDomain",
    "BrainSenseLfp",
    "IndefiniteStreaming",
    "LFPMontage",
    "LfpMontageTimeDomain",
    "DiagnosticData",
    "Impedance",
    "SessionDate",
    "PatientInformation",
    "BatteryInformation",
    "SenseChannelTests",
];

const TD_SECTIONS: [&str; 4] = [
    "BrainSenseTimeDomain",
    "IndefiniteStreaming",
    "SenseChannelTests",
    "CalibrationTests",
];

const LIST_KEYS: [&str; 21] = [
    "BrainSenseTimeDomain",
    "BrainSenseLfp",
    "IndefiniteStreaming",
    "LfpMontageTimeDomain",
    "LFPMontage",
    "BrainSenseSurveys",
    "BrainSenseSurveysTimeDomain",
    "SenseChannelTests",
    "CalibrationTests",
    "Impedance",
    "GroupHistory",
    "Monopolar",
    "Bipolar",
    "SensingChannel",
    "ElectrodeState",
    "Programs",
    "LfpData",
    "Annotations",
    "GroupUsagePercentage",
    "RechargeCount",
    "MostRecentInSessionSignalCheck",
];

const VALID_CONTACTS: [&str; 10] = ["0", "1", "1a", "1b", "1c", "2", "2a", "2b", "2c", "3"];

pub fn fmt_size(n: usize) -> String {
    if n >= 1_000_000 {
        format!("{:.1} MB", n as f64 / 1e6)
    } else {
        format!("{:.0} kB", n as f64 / 1e3)
    }
}

fn as_vec(v: Option<&Value>) -> Vec<Value> {
    match v {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(a)) => a.clone(),
        Some(o @ Value::Object(_)) => vec![o.clone()],
        _ => Vec::new(),
    }
}

fn td_len(item: &Value) -> usize {
    match item.get("TimeDomainData") {
        Some(Value::Array(a)) => a.len(),
        Some(Value::Number(_)) => 1,
        _ => 0,
    }
}

fn numeric_ok(val: Option<&Value>) -> bool {
    let arr = match val.and_then(|v| v.as_array()) {
        Some(a) if !a.is_empty() => a,
        _ => return false,
    };
    let n = arr.len();
    let probe = 200usize;
    let mut total = 0usize;
    let mut good = 0usize;
    for x in arr.iter().take(probe) {
        total += 1;
        if x.as_f64().map(|f| f.is_finite()).unwrap_or(false) {
            good += 1;
        }
    }
    if n > probe {
        for x in arr.iter().skip(n.saturating_sub(probe)) {
            total += 1;
            if x.as_f64().map(|f| f.is_finite()).unwrap_or(false) {
                good += 1;
            }
        }
    }
    good as f64 >= 0.9 * total as f64
}

fn hemi_of_channel(ch: &str) -> &'static str {
    let u = ch.to_uppercase();
    if u.contains("LEFT") {
        "Left"
    } else if u.contains("RIGHT") {
        "Right"
    } else {
        ""
    }
}

pub fn shape_fix(val: &Value, fixes: &mut Vec<String>) -> Value {
    shape_fix_walk(val, "", "", fixes)
}

fn shape_fix_walk(val: &Value, parent: &str, path: &str, fixes: &mut Vec<String>) -> Value {
    match val {
        Value::Object(map) => {
            let mut new_map = Map::new();
            for (k, v) in map {
                let mut key = k.clone();
                if key == "HemisphereLocationDef_Left" && !map.contains_key("HemisphereLocationDef.Left") {
                    fixes.push(format!("{path}{k}: MATLAB field name restored to HemisphereLocationDef.Left"));
                    key = "HemisphereLocationDef.Left".to_string();
                } else if key == "HemisphereLocationDef_Right" && !map.contains_key("HemisphereLocationDef.Right") {
                    fixes.push(format!("{path}{k}: MATLAB field name restored to HemisphereLocationDef.Right"));
                    key = "HemisphereLocationDef.Right".to_string();
                }

                let parent_list = matches!(
                    (parent, key.as_str()),
                    ("Groups", "Final" | "Initial")
                        | ("LeadConfiguration", "Final" | "Initial")
                        | ("Impedance", "Hemisphere")
                        | ("DiagnosticData", "EventLogs" | "LfpFrequencySnapshotEvents")
                );
                let must_list = LIST_KEYS.contains(&key.as_str()) || parent_list;

                let fixed_v = if must_list && v.is_object() {
                    fixes.push(format!("{path}{key}: single object wrapped into a list"));
                    Value::Array(vec![shape_fix_walk(v, &key, &format!("{path}{key}."), fixes)])
                } else if key == "TimeDomainData" && v.is_number() {
                    Value::Array(vec![v.clone()])
                } else {
                    shape_fix_walk(v, &key, &format!("{path}{key}."), fixes)
                };
                new_map.insert(key, fixed_v);
            }
            Value::Object(new_map)
        }
        Value::Array(arr) => {
            if parent == "GroupHistory" {
                let mut out = Vec::with_capacity(arr.len());
                for item in arr {
                    let mut walked = shape_fix_walk(item, "", path, fixes);
                    if let Some(obj) = walked.as_object_mut() {
                        if let Some(g) = obj.get("Groups").cloned() {
                            if g.is_object() {
                                obj.insert("Groups".into(), Value::Array(vec![g]));
                            }
                        }
                    }
                    out.push(walked);
                }
                Value::Array(out)
            } else {
                Value::Array(
                    arr.iter()
                        .map(|x| shape_fix_walk(x, parent, path, fixes))
                        .collect(),
                )
            }
        }
        other => other.clone(),
    }
}

pub fn normalize_percept(d: &Value, fixes: &mut Vec<String>) -> (Value, Vec<String>) {
    let mut out = shape_fix(d, fixes);
    let mut bstd: Vec<Value> = as_vec(out.get("BrainSenseTimeDomain"))
        .into_iter()
        .filter(|x| x.is_object())
        .collect();
    let mut origins = vec!["BrainSense streaming".to_string(); bstd.len()];

    let extra: Vec<Value> = as_vec(out.get("IndefiniteStreaming"))
        .into_iter()
        .filter(|x| x.is_object() && td_len(x) >= MIN_TD_SAMPLES)
        .collect();
    if !extra.is_empty() {
        fixes.push(format!("IndefiniteStreaming: {} off-stim channel(s) added as streams", extra.len()));
        origins.extend(vec!["Indefinite streaming".to_string(); extra.len()]);
        bstd.extend(extra);
    }

    let usable_stream = bstd.iter().any(|x| td_len(x) >= MIN_TD_SAMPLES);
    if !usable_stream {
        let mut tests = Vec::new();
        for (sec, lab) in [("SenseChannelTests", "Sense channel test"), ("CalibrationTests", "Calibration test")] {
            for x in as_vec(out.get(sec)) {
                if x.is_object() && td_len(&x) >= MIN_TD_SAMPLES {
                    tests.push((x, lab.to_string()));
                }
            }
        }
        if !tests.is_empty() {
            fixes.push(format!(
                "No streaming recordings — {} sense/calibration test snippet(s) used as signals",
                tests.len()
            ));
            for (t, lab) in tests {
                bstd.push(t);
                origins.push(lab);
            }
        }
    }

    if let Some(obj) = out.as_object_mut() {
        obj.insert("BrainSenseTimeDomain".into(), Value::Array(bstd));
    }
    (out, origins)
}

pub fn is_bravo(d: &Value) -> bool {
    if let Some(obj) = d.as_object() {
        return obj.contains_key("data")
            && (obj.contains_key("Contact") || obj.contains_key("TherapyParameters"))
            && obj.get("data").map(|v| v.is_array()).unwrap_or(false);
    }
    false
}

pub fn detect_family(d: &Value) -> &'static str {
    if let Some(arr) = d.as_array() {
        if !arr.is_empty() && arr.iter().all(|x| !x.is_object() || is_bravo(x)) && arr.iter().any(is_bravo) {
            return "bravo";
        }
    }
    if is_bravo(d) {
        return "bravo";
    }
    if let Some(obj) = d.as_object() {
        let hits = PERCEPT_MARKERS.iter().filter(|&&k| obj.contains_key(k)).count();
        if hits >= 2 || TD_SECTIONS.iter().any(|&k| obj.contains_key(k)) {
            return "percept";
        }
        if obj.len() == 1 && obj.contains_key("GroupHistory") {
            return "group_history";
        }
    }
    "unknown"
}

fn family_label(fam: &str) -> &'static str {
    match fam {
        "percept" => "Medtronic Percept session report",
        "bravo" => "Amplitude titration export (Bravo-style)",
        "group_history" => "Percept GroupHistory export",
        "invalid" => "Not valid JSON",
        _ => "Unrecognised JSON",
    }
}

fn make_capabilities(
    n_streams: usize,
    n_sweep: usize,
    max_steps: usize,
    montage: usize,
    trends: bool,
    imp: bool,
    groups: usize,
) -> Value {
    json!([
        {"analysis": "LFP trace · PSD · spectrogram · β/FTG · phase", "ok": n_streams > 0,
         "why": if n_streams > 0 { format!("{n_streams} time-domain signal(s)") } else { "needs ≥ 1 time-domain signal (≥ 4 s)".into() }},
        {"analysis": "Dose–response · game theory · risk · options", "ok": n_sweep > 0,
         "why": if n_sweep > 0 { format!("{n_sweep} amplitude sweep(s), up to {max_steps} steps") } else { "needs a stream with ≥ 2 stimulation amplitudes".into() }},
        {"analysis": "Graph signal processing (GSP)", "ok": max_steps >= 3,
         "why": if max_steps >= 3 { format!("{max_steps} amplitude nodes") } else { "needs ≥ 3 amplitude steps in one stream".into() }},
        {"analysis": "Directional montage survey", "ok": montage > 0,
         "why": if montage > 0 { format!("{montage} bipolar pair spectra") } else { "no LFPMontage section".into() }},
        {"analysis": "Chronic LFP trend", "ok": trends,
         "why": if trends { "LFPTrendLogs present" } else { "no LFPTrendLogs" }},
        {"analysis": "Impedance matrix", "ok": imp,
         "why": if imp { "impedance results present" } else { "no impedance results" }},
        {"analysis": "Therapy groups", "ok": groups > 0,
         "why": if groups > 0 { format!("{groups} group(s)") } else { "no Groups section".into() }},
    ])
}

pub fn inspect_value(d: &Value, name: &str, size: usize) -> Value {
    #[cfg(not(target_arch = "wasm32"))]
    let t0 = Instant::now();
    let fam = detect_family(d);
    let mut checks: Vec<Value> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    let mut fixes: Vec<String> = Vec::new();
    let mut ok = false;
    let mut status = "error";
    let summary;
    let mut capabilities = json!([]);

    if fam == "percept" {
        let (nd, origins) = normalize_percept(d, &mut fixes);
        // deduplicate fixes up to 12
        let mut seen_f = HashSet::new();
        fixes.retain(|x| seen_f.insert(x.clone()));
        fixes.truncate(12);

        let tds = nd
            .get("BrainSenseTimeDomain")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        let mut good = 0usize;
        let mut bad = 0usize;
        let mut short = 0usize;
        let mut fs_set = BTreeSet::new();
        let mut hemis = BTreeSet::new();
        let mut durs: Vec<f64> = Vec::new();
        let mut by_origin: BTreeMap<String, usize> = BTreeMap::new();

        for (x, org) in tds.iter().zip(origins.iter()) {
            let n = td_len(x);
            if !numeric_ok(x.get("TimeDomainData")) {
                bad += 1;
                continue;
            }
            if n < MIN_TD_SAMPLES {
                if n >= 32 {
                    short += 1;
                }
                continue;
            }
            let fs = x.get("SampleRateInHz").and_then(|v| v.as_f64()).unwrap_or(250.0);
            good += 1;
            fs_set.insert(fs.round() as i64);
            let h = hemi_of_channel(x.get("Channel").and_then(|v| v.as_str()).unwrap_or(""));
            if !h.is_empty() {
                hemis.insert(h.to_string());
            }
            durs.push(n as f64 / fs.max(1.0));
            *by_origin.entry(org.clone()).or_insert(0) += 1;
        }

        let mut sweeps = 0usize;
        let mut max_steps = 0usize;
        for b in as_vec(nd.get("BrainSenseLfp")) {
            let mut amps = BTreeSet::new();
            for row in as_vec(b.get("LfpData")) {
                for side in ["Left", "Right"] {
                    if let Some(ma) = row.get(side).and_then(|s| s.get("mA")).and_then(|v| v.as_f64()) {
                        amps.insert((ma * 10.0).round() as i64);
                    }
                }
            }
            if amps.len() >= 2 {
                sweeps += 1;
                max_steps = max_steps.max(amps.len());
            }
        }

        if good > 0 {
            let src = by_origin
                .iter()
                .map(|(k, v)| format!("{v} {k}"))
                .collect::<Vec<_>>()
                .join(" + ");
            let hemi_s = if hemis.is_empty() {
                "?".to_string()
            } else {
                hemis.into_iter().collect::<Vec<_>>().join("/")
            };
            let fs_s = fs_set
                .into_iter()
                .map(|f| format!("{f}"))
                .collect::<Vec<_>>()
                .join(", ");
            let dmin = durs.iter().copied().fold(f64::INFINITY, f64::min);
            let dmax = durs.iter().copied().fold(0.0f64, f64::max);
            checks.push(json!({
                "item": "Time-domain LFP",
                "status": "ok",
                "detail": format!("{good} signal(s): {src} · {hemi_s} · {fs_s} Hz · {dmin:.0}–{dmax:.0} s")
            }));
        } else {
            checks.push(json!({
                "item": "Time-domain LFP",
                "status": "missing",
                "detail": "no BrainSense / indefinite streaming or test signals ≥ 4 s"
            }));
        }

        if short > 0 {
            warnings.push(format!(
                "{short} short time-domain entr{} (< 4 s) will also load but give unreliable spectra",
                if short == 1 { "y" } else { "ies" }
            ));
        }
        if bad > 0 {
            warnings.push(format!(
                "{bad} time-domain entr{} skipped (empty or non-numeric samples)",
                if bad == 1 { "y" } else { "ies" }
            ));
        }

        checks.push(json!({
            "item": "Stimulation amplitude sweeps",
            "status": if sweeps > 0 { "ok" } else if good > 0 { "warn" } else { "missing" },
            "detail": if sweeps > 0 {
                format!("{sweeps} stream(s) with ≥ 2 mA steps (max {max_steps})")
            } else if good > 0 {
                "streams are single-amplitude / off-stim".to_string()
            } else {
                "no BrainSenseLfp".to_string()
            }
        }));

        let montage = as_vec(nd.get("LFPMontage"))
            .iter()
            .filter(|m| m.get("LFPMagnitude").and_then(|v| v.as_array()).map(|a| !a.is_empty()).unwrap_or(false))
            .count();
        let mtd = as_vec(nd.get("LfpMontageTimeDomain"))
            .iter()
            .filter(|m| td_len(m) >= 100)
            .count();
        checks.push(json!({
            "item": "Directional montage survey",
            "status": if montage > 0 { "ok" } else { "missing" },
            "detail": if montage > 0 { format!("{montage} pair spectra · {mtd} survey time series") } else { "no LFPMontage".into() }
        }));

        let trends = nd
            .get("DiagnosticData")
            .and_then(|dd| dd.get("LFPTrendLogs"))
            .and_then(|v| v.as_object())
            .map(|o| !o.is_empty())
            .unwrap_or(false);
        let snaps = as_vec(nd.get("DiagnosticData").and_then(|dd| dd.get("LfpFrequencySnapshotEvents"))).len();
        checks.push(json!({
            "item": "Chronic trends & snapshots",
            "status": if trends || snaps > 0 { "ok" } else { "missing" },
            "detail": format!("{} · {snaps} event snapshot(s)", if trends { "LFPTrendLogs" } else { "no trend logs" })
        }));

        let mut imp_n = 0usize;
        for it in as_vec(nd.get("Impedance")) {
            for hb in as_vec(it.get("Hemisphere")) {
                imp_n += as_vec(hb.get("SessionImpedance").and_then(|si| si.get("Monopolar"))).len();
            }
        }
        checks.push(json!({
            "item": "Impedance",
            "status": if imp_n > 0 { "ok" } else { "missing" },
            "detail": if imp_n > 0 { format!("{imp_n} monopolar values") } else { "no impedance results".into() }
        }));

        let groups = as_vec(nd.get("Groups").and_then(|g| g.get("Final"))).len()
            + as_vec(nd.get("Groups").and_then(|g| g.get("Initial"))).len();
        let leads = {
            let f = as_vec(nd.get("LeadConfiguration").and_then(|l| l.get("Final"))).len();
            if f > 0 { f } else { as_vec(nd.get("LeadConfiguration").and_then(|l| l.get("Initial"))).len() }
        };
        checks.push(json!({
            "item": "Leads & therapy groups",
            "status": if groups > 0 || leads > 0 { "ok" } else { "missing" },
            "detail": format!("{leads} lead(s) · {groups} group(s)")
        }));

        capabilities = make_capabilities(good, sweeps, max_steps, montage, trends, imp_n > 0, groups);
        if good > 0 {
            status = "ready";
            ok = true;
            summary = format!("{good} LFP signal(s) ready for the full pipeline");
        } else if montage > 0 || trends || snaps > 0 {
            status = "partial";
            ok = true;
            summary = "No time-domain LFP — survey / trend objects only".into();
            warnings.push("Signal objects (LFP, PSD, spectrogram, game theory, risk, options, GSP) will be empty".into());
        } else {
            errors.push("This Percept file contains no LFP signals, survey spectra or trend logs that the pipeline can analyse.".into());
            summary = "Nothing to analyse".into();
        }
    } else if fam == "group_history" {
        let n = as_vec(d.get("GroupHistory")).len();
        checks.push(json!({"item": "Therapy group history", "status": "ok", "detail": format!("{n} session(s) of group settings")}));
        checks.push(json!({"item": "Time-domain LFP", "status": "missing", "detail": "history-only export (no recordings)"}));
        errors.push("This is a GroupHistory-only export: it lists past therapy settings but contains no LFP data.".into());
        summary = "Therapy history only — no signals".into();
    } else if fam == "bravo" {
        // Basic Bravo support
        let docs: Vec<&Value> = if let Some(a) = d.as_array() {
            a.iter().collect()
        } else {
            vec![d]
        };
        let (nd, _) = bravo_to_percept(&docs, &mut fixes);
        let n_tds = nd.get("BrainSenseTimeDomain").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
        fixes.push(format!("Sampling rate not stored in the file — assumed {ASSUMED_FS_BRAVO:.0} Hz (Percept)"));
        capabilities = make_capabilities(n_tds, if n_tds > 0 { 1 } else { 0 }, 3, 0, false, false, if n_tds > 0 { 1 } else { 0 });
        if n_tds > 0 {
            status = "ready";
            ok = true;
            summary = format!("Amplitude titration · {n_tds} channel(s) ready for the pipeline");
            checks.push(json!({"item": "Time-domain LFP", "status": "ok", "detail": format!("{n_tds} channel(s)")}));
        } else {
            errors.push("The titration file has no non-empty numeric time series.".into());
            summary = "No usable samples".into();
        }
    } else {
        let keys: Vec<String> = d
            .as_object()
            .map(|o| o.keys().take(8).cloned().collect())
            .unwrap_or_default();
        errors.push(format!(
            "No known DBS/LFP structure was found (top-level keys: {}). Expected a Percept session report or titration export.",
            keys.join(", ")
        ));
        summary = "Unrecognised structure".into();
    }

    #[cfg(not(target_arch = "wasm32"))]
    let elapsed_s = round_n(t0.elapsed().as_secs_f64(), 2);
    #[cfg(target_arch = "wasm32")]
    let elapsed_s = 0.0;

    json!({
        "ok": ok,
        "status": status,
        "format": fam,
        "format_label": family_label(fam),
        "file": name,
        "size": if size > 0 { fmt_size(size) } else { String::new() },
        "summary": summary,
        "checks": checks,
        "capabilities": capabilities,
        "warnings": warnings,
        "errors": errors,
        "fixes": fixes,
        "elapsed_s": elapsed_s,
    })
}

fn bravo_to_percept(docs: &[&Value], _fixes: &mut Vec<String>) -> (Value, Vec<String>) {
    let mut bstd = Vec::new();
    let mut bsl = Vec::new();
    let mut origins = Vec::new();
    let mut leads: BTreeMap<String, String> = BTreeMap::new();
    let mut t_base = 0usize;

    for d in docs {
        let contact = d.get("Contact").and_then(|v| v.as_str()).unwrap_or("");
        let hemi = if contact.to_lowercase().contains("right") { "Right" } else { "Left" };
        let date = d.get("Date").and_then(|v| v.as_str()).unwrap_or("2000-01-01");
        let date10: String = date.chars().take(10).collect();
        leads.entry(hemi.to_string()).or_insert_with(|| "UNKNOWN".to_string());

        for blk in as_vec(d.get("data")) {
            let segs = as_vec(blk.get("Timeseries_Data"));
            let mut by_ch: BTreeMap<String, Vec<Value>> = BTreeMap::new();
            for s in segs {
                if let Some(ch) = s.get("Channel").and_then(|v| v.as_str()) {
                    by_ch.entry(ch.to_string()).or_default().push(s);
                }
            }
            for (ch, items) in by_ch {
                let ch_hemi = if ch.to_lowercase().contains("right") { "Right" } else { "Left" };
                let mut samples = Vec::new();
                let mut steps = Vec::new();
                for it in items {
                    if let Some(arr) = it.get("Timeseries").and_then(|v| v.as_array()) {
                        if !arr.is_empty() && numeric_ok(Some(&Value::Array(arr.clone()))) {
                            let amp = it.get("Stim_Amplitude").and_then(|v| v.as_f64()).unwrap_or(0.0);
                            steps.push((amp, samples.len(), arr.len()));
                            for v in arr {
                                samples.push(v.as_f64().unwrap_or(0.0));
                            }
                        }
                    }
                }
                if samples.len() < MIN_TD_SAMPLES {
                    continue;
                }
                let t0 = format!("{date10}T08:{:02}:{:02}.000Z", (t_base / 60) % 60, t_base % 60);
                t_base += 7;
                let chan = format!("ZERO_TWO_{}", ch_hemi.to_uppercase());
                let n_tot = samples.len();
                let mut rows = Vec::new();
                let n_rows = (n_tot as f64 / ASSUMED_FS_BRAVO * 2.0) as usize + 1;
                for k in 0..n_rows {
                    let idx = (k as f64 * ASSUMED_FS_BRAVO / 2.0) as usize;
                    let amp = steps
                        .iter()
                        .find(|&&(_, st, ln)| idx >= st && idx < st + ln)
                        .map(|&(a, _, _)| a)
                        .unwrap_or_else(|| steps.last().map(|x| x.0).unwrap_or(0.0));
                    rows.push(json!({"TicksInMs": k * 500, ch_hemi: {"mA": amp, "LFP": 0}}));
                }
                bstd.push(json!({
                    "Channel": chan,
                    "SampleRateInHz": ASSUMED_FS_BRAVO,
                    "FirstPacketDateTime": t0,
                    "TimeDomainData": samples,
                }));
                bsl.push(json!({
                    "Channel": chan,
                    "SampleRateInHz": 2,
                    "FirstPacketDateTime": t0,
                    "TherapySnapshot": {ch_hemi: {"RateInHertz": 125.0, "PulseWidthInMicroSecond": 60.0, "ElectrodeState": []}},
                    "LfpData": rows,
                }));
                origins.push("Bravo titration".to_string());
            }
        }
    }

    let lead_arr: Vec<Value> = leads
        .into_iter()
        .map(|(h, t)| json!({"Hemisphere": format!("HemisphereLocationDef.{h}"), "Model": "LeadModelDef.RING_4_CONTACT", "LeadLocation": format!("LeadLocationDef.{t}")}))
        .collect();

    let doc = json!({
        "SessionDate": "2000-01-01T08:00:00Z",
        "DataVersion": "bravo-titration",
        "PatientInformation": {"Final": {"Diagnosis": "DiagnosisTypeDef.Unknown"}},
        "DeviceInformation": {"Final": {"Neurostimulator": "Bravo export", "NeurostimulatorModel": "titration"}},
        "LeadConfiguration": {"Final": lead_arr},
        "Groups": {"Final": [], "Initial": []},
        "BrainSenseTimeDomain": bstd,
        "BrainSenseLfp": bsl,
    });
    (doc, origins)
}

fn clean_impedances(payload: &mut Value) {
    if let Some(imps) = payload.get_mut("impedances").and_then(|v| v.as_object_mut()) {
        for (_, imp) in imps.iter_mut() {
            if let Some(mono) = imp.get_mut("monopolar").and_then(|v| v.as_object_mut()) {
                mono.retain(|c, _| VALID_CONTACTS.contains(&c.as_str()) || c == "Case");
            }
            if let Some(bip) = imp.get_mut("bipolar").and_then(|v| v.as_array_mut()) {
                bip.retain(|b| {
                    let e1 = b.get("e1").and_then(|v| v.as_str()).unwrap_or("");
                    let e2 = b.get("e2").and_then(|v| v.as_str()).unwrap_or("");
                    VALID_CONTACTS.contains(&e1) && VALID_CONTACTS.contains(&e2)
                });
            }
        }
    }
}

pub fn load_value(d: &Value, name: &str, ftg_half_bw: f64, size: usize) -> Result<(FullStore, Value), String> {
    let rep = inspect_value(d, name, size);
    if !rep.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
        let errs: Vec<String> = rep
            .get("errors")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default();
        return Err(if errs.is_empty() {
            rep.get("summary").and_then(|v| v.as_str()).unwrap_or("not usable").to_string()
        } else {
            errs.join(" ")
        });
    }

    let mut fixes = Vec::new();
    let (nd, origins) = if rep.get("format").and_then(|v| v.as_str()) == Some("bravo") {
        let docs: Vec<&Value> = if let Some(a) = d.as_array() {
            a.iter().collect()
        } else {
            vec![d]
        };
        bravo_to_percept(&docs, &mut fixes)
    } else {
        normalize_percept(d, &mut fixes)
    };

    let mut store = parse_percept_value(name, &nd, ftg_half_bw);
    // Tag recording origins
    if let Some(recs) = store.payload.get_mut("recordings").and_then(|v| v.as_array_mut()) {
        for r in recs {
            if let Some(id_s) = r.get("id").and_then(|v| v.as_str()) {
                if let Some(rest) = id_s.strip_prefix("stream_") {
                    if let Some(idx_s) = rest.split('_').next() {
                        if let Ok(idx) = idx_s.parse::<usize>() {
                            if let Some(org) = origins.get(idx) {
                                if let Some(obj) = r.as_object_mut() {
                                    obj.insert("origin".into(), json!(org));
                                    if org != "BrainSense streaming" {
                                        let short = match org.as_str() {
                                            "Indefinite streaming" => "indefinite",
                                            "Sense channel test" => "sense test",
                                            "Calibration test" => "calibration",
                                            other => other,
                                        };
                                        let cur = obj.get("label").and_then(|v| v.as_str()).unwrap_or("").to_string();
                                        obj.insert("label".into(), json!(format!("{cur} · {short}")));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    if let Some(meta) = store.payload.get_mut("metadata").and_then(|v| v.as_object_mut()) {
        meta.insert("input_format".into(), nd.get("DataVersion").cloned().unwrap_or(json!("")));
        meta.insert(
            "input_report".into(),
            json!({
                "format_label": rep["format_label"],
                "status": rep["status"],
                "summary": rep["summary"],
            }),
        );
    }
    clean_impedances(&mut store.payload);
    Ok((store, rep))
}

pub fn load_path(path: &Path, ftg_half_bw: f64) -> Result<(FullStore, Value), String> {
    let raw = std::fs::read(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("data.json");
    load_bytes(&raw, name, ftg_half_bw)
}

pub fn load_bytes(raw: &[u8], name: &str, ftg_half_bw: f64) -> Result<(FullStore, Value), String> {
    let text = std::str::from_utf8(raw)
        .map(|s| s.trim_start_matches('\u{feff}'))
        .map_err(|_| "The file is not valid UTF-8 text — export it as JSON.".to_string())?;
    let val: Value = serde_json::from_str(text).map_err(|e| format!("Invalid JSON: {e}"))?;
    load_value(&val, name, ftg_half_bw, raw.len())
}

pub fn inspect_bytes(raw: &[u8], name: &str) -> Value {
    let text = match std::str::from_utf8(raw) {
        Ok(s) => s.trim_start_matches('\u{feff}'),
        Err(_) => {
            return json!({
                "ok": false, "status": "error", "format": "invalid", "format_label": "Not valid JSON",
                "file": name, "size": fmt_size(raw.len()), "summary": "Binary file",
                "checks": [], "capabilities": [], "warnings": [],
                "errors": ["The file is not text (binary data) — export it as JSON."], "fixes": [], "elapsed_s": 0.0
            });
        }
    };
    match serde_json::from_str::<Value>(text) {
        Ok(val) => inspect_value(&val, name, raw.len()),
        Err(e) => json!({
            "ok": false, "status": "error", "format": "invalid", "format_label": "Not valid JSON",
            "file": name, "size": fmt_size(raw.len()), "summary": "Invalid JSON",
            "checks": [], "capabilities": [], "warnings": [],
            "errors": [format!("JSON syntax error: {e}")], "fixes": [], "elapsed_s": 0.0
        }),
    }
}

pub fn inspect_path(path: &Path) -> Value {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("data.json");
    match std::fs::read(path) {
        Ok(raw) => inspect_bytes(&raw, name),
        Err(e) => json!({
            "ok": false, "status": "error", "format": "invalid", "format_label": "File not found",
            "file": name, "size": "", "summary": "Missing file",
            "checks": [], "capabilities": [], "warnings": [],
            "errors": [format!("File not found: {} ({e})", path.display())], "fixes": [], "elapsed_s": 0.0
        }),
    }
}

/// Scan a folder for `.json` files (skipping hidden/target/node_modules dirs).
pub fn scan_folder(folder: &Path, max_files: usize) -> Vec<Value> {
    let mut out = Vec::new();
    if !folder.exists() {
        return out;
    }
    let mut stack: Vec<PathBuf> = vec![folder.to_path_buf()];
    let mut found: Vec<PathBuf> = Vec::new();

    while let Some(dir) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let p = entry.path();
            let fname = entry.file_name();
            let fstr = fname.to_string_lossy();
            if fstr.starts_with('.') || fstr == "target" || fstr == "node_modules" || fstr == "web" || fstr == "crates" {
                continue;
            }
            // our own JSON exports are results, not recordings
            if fstr.starts_with("fixelfield_") && fstr.ends_with("_analysis.json") {
                continue;
            }
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("json")).unwrap_or(false) {
                found.push(p);
            }
        }
    }
    found.sort();

    for p in found.into_iter().take(max_files) {
        let sz = std::fs::metadata(&p).map(|m| m.len() as usize).unwrap_or(0);
        let rel = p
            .strip_prefix(folder)
            .unwrap_or(&p)
            .to_string_lossy()
            .replace('\\', "/");
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        let parent_rel = p
            .parent()
            .and_then(|par| par.strip_prefix(folder).ok())
            .map(|x| x.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        out.push(json!({
            "path": p.to_string_lossy().to_string(),
            "name": name,
            "rel": rel,
            "folder": parent_rel,
            "size": fmt_size(sz),
            "bytes": sz,
        }));
    }
    out
}

/// Simple digest for deduplication when merging sessions.
fn json_digest(v: &Value) -> String {
    let s = serde_json::to_string(v).unwrap_or_default();
    format!("{:x}", md5::compute(s.as_bytes()))
}

/// Merge a second Percept document into `base` (both shape-fixed).
pub fn merge_percept(base: &Value, new_doc: &Value, name: &str) -> Result<(Value, Value), Vec<String>> {
    let mut conflicts = Vec::new();
    let warnings: Vec<String> = Vec::new();
    let mut added: HashMap<String, usize> = HashMap::new();
    let mut dup = 0usize;

    let serial = |d: &Value| -> String {
        for st in ["Final", "Initial"] {
            if let Some(s) = d
                .get("DeviceInformation")
                .and_then(|di| di.get(st))
                .and_then(|x| x.get("NeurostimulatorSerialNumber"))
                .and_then(|v| v.as_str())
            {
                if !s.is_empty() {
                    return s.to_string();
                }
            }
        }
        String::new()
    };
    let sa = serial(base);
    let sb = serial(new_doc);
    if !sa.is_empty() && !sb.is_empty() && sa != sb {
        conflicts.push(format!("different neurostimulator (serial {sa} vs {sb})"));
    }

    let mut out = base.as_object().cloned().unwrap_or_default();
    if let Some(new_map) = new_doc.as_object() {
        for (k, v) in new_map {
            if let Some(new_arr) = v.as_array() {
                if k == "Impedance" {
                    if !out.contains_key(k) {
                        out.insert(k.clone(), v.clone());
                        *added.entry(k.clone()).or_insert(0) += 1;
                    }
                    continue;
                }
                let mut cur = out
                    .get(k)
                    .and_then(|x| x.as_array())
                    .cloned()
                    .unwrap_or_default();
                let mut digests: HashSet<String> = cur.iter().map(json_digest).collect();
                for it in new_arr {
                    let dg = json_digest(it);
                    if digests.contains(&dg) {
                        dup += 1;
                        continue;
                    }
                    digests.insert(dg);
                    cur.push(it.clone());
                    *added.entry(k.clone()).or_insert(0) += 1;
                }
                out.insert(k.clone(), Value::Array(cur));
            } else if !out.contains_key(k) {
                out.insert(k.clone(), v.clone());
            }
        }
    }

    if !conflicts.is_empty() {
        return Err(conflicts);
    }

    let summary_parts: Vec<String> = added
        .iter()
        .filter(|(_, &n)| n > 0)
        .map(|(k, &n)| format!("+{n} {k}"))
        .collect();
    let summary = summary_parts.join(", ");
    let nothing_new = summary.is_empty();
    let _ = (name, strip_enum(None));

    Ok((
        Value::Object(out),
        json!({
            "added": added,
            "duplicates": dup,
            "warnings": warnings,
            "summary": summary,
            "nothing_new": nothing_new,
        }),
    ))
}
