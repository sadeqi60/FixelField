//! Reports and exports: the printable HTML report, CSV tables, JSON, BibTeX and the ZIP bundle.

use crate::citations::{references_bibtex, references_plain_text, REFERENCES};
use base64::Engine;
use serde_json::{json, Value};
use std::fmt::Write as FmtWrite;
use std::io::Write;
use std::path::Path;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

pub fn diagnose(report_dir: &Path) -> String {
    format!(
        "Report and exports are ready.\n\
         HTML report, CSV tables, JSON, BibTeX and ZIP bundle are written by the server.\n\
         Canvas SVG and PNG are drawn by the browser.\n\
         Files are saved in {}",
        report_dir.display()
    )
}

pub fn build_export(payload: &Value, req: &Value, report_dir: &Path) -> Value {
    #[cfg(not(target_arch = "wasm32"))]
    let t0 = Instant::now();
    let elapsed = || -> f64 {
        #[cfg(not(target_arch = "wasm32"))]
        { (t0.elapsed().as_secs_f64() * 100.0).round() / 100.0 }
        #[cfg(target_arch = "wasm32")]
        { 0.0 }
    };
    let rid = req.get("id").and_then(|v| v.as_str()).unwrap_or("");
    let action = req.get("action").and_then(|v| v.as_str()).unwrap_or("");

    if action == "diagnose" {
        return json!({
            "id": rid,
            "ok": true,
            "title": "Export setup check",
            "message": diagnose(report_dir),
            "elapsed_s": elapsed(),
        });
    }

    let formats: Vec<String> = req
        .get("formats")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_else(|| vec!["zip".to_string()]);

    let meta = payload.get("metadata").unwrap_or(&Value::Null);
    let stem = meta
        .get("file_name")
        .and_then(|v| v.as_str())
        .unwrap_or("fixelfield_session")
        .trim_end_matches(".json")
        .replace(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-', "_");

    let canvas_svg = req.get("canvas_svg").and_then(|v| v.as_str()).unwrap_or("");
    let html_report = build_html_report(payload, req);
    let summary_csv = build_summary_csv(payload);
    let gt_csv = build_gt_csv(payload);
    let risk_csv = build_risk_csv(payload);
    let opt_csv = build_options_csv(payload);
    let gsp_csv = build_gsp_csv(payload);
    let bib_txt = references_bibtex();
    let ref_txt = references_plain_text();
    let payload_json = serde_json::to_string_pretty(payload).unwrap_or_else(|_| "{}".into());

    let mut out_files: Vec<(String, String, Vec<u8>)> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    for fmt in &formats {
        match fmt.as_str() {
            "svg" => {
                if !canvas_svg.is_empty() {
                    out_files.push((
                        format!("fixelfield_{stem}_canvas.svg"),
                        "image/svg+xml".to_string(),
                        canvas_svg.as_bytes().to_vec(),
                    ));
                }
            }
            "json" => {
                out_files.push((
                    format!("fixelfield_{stem}_analysis.json"),
                    "application/json".to_string(),
                    payload_json.as_bytes().to_vec(),
                ));
            }
            "csv" => {
                out_files.push((
                    format!("fixelfield_{stem}_recordings.csv"),
                    "text/csv".to_string(),
                    summary_csv.as_bytes().to_vec(),
                ));
            }
            "bib" | "bibtex" => {
                out_files.push((
                    format!("fixelfield_{stem}_references.bib"),
                    "application/x-bibtex".to_string(),
                    bib_txt.as_bytes().to_vec(),
                ));
            }
            "pdf" | "html" | "docx" => {
                out_files.push((
                    format!("fixelfield_{stem}_report.html"),
                    "text/html".to_string(),
                    html_report.as_bytes().to_vec(),
                ));
                if fmt == "pdf" || fmt == "docx" {
                    warnings.push(format!(
                        "There is no direct {fmt} export, so this is the HTML report. Print it and choose Save as PDF."
                    ));
                }
            }
            "zip" => {
                let mut buf = std::io::Cursor::new(Vec::new());
                {
                    let mut zw = ZipWriter::new(&mut buf);
                    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
                    let entries: Vec<(String, &[u8])> = vec![
                        (format!("fixelfield_{stem}_report.html"), html_report.as_bytes()),
                        (format!("tables/recordings_spectral.csv"), summary_csv.as_bytes()),
                        (format!("tables/game_theory_arms.csv"), gt_csv.as_bytes()),
                        (format!("tables/tail_risk_evt.csv"), risk_csv.as_bytes()),
                        (format!("tables/real_options_ou.csv"), opt_csv.as_bytes()),
                        (format!("tables/graph_signal_processing.csv"), gsp_csv.as_bytes()),
                        (format!("citations/references.bib"), bib_txt.as_bytes()),
                        (format!("citations/references.txt"), ref_txt.as_bytes()),
                        (format!("fixelfield_{stem}_analysis.json"), payload_json.as_bytes()),
                    ];
                    for (fname, data) in entries {
                        let _ = zw.start_file(fname, opts);
                        let _ = zw.write_all(data);
                    }
                    if !canvas_svg.is_empty() {
                        let _ = zw.start_file(format!("figures/fixelfield_{stem}_canvas.svg"), opts);
                        let _ = zw.write_all(canvas_svg.as_bytes());
                    }
                    let _ = zw.finish();
                }
                out_files.push((
                    format!("fixelfield_{stem}_bundle.zip"),
                    "application/zip".to_string(),
                    buf.into_inner(),
                ));
            }
            _ => {}
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    let _ = std::fs::create_dir_all(report_dir);
    let mut saved: Vec<String> = Vec::new();
    let mut files_json = Vec::new();
    let b64 = base64::engine::general_purpose::STANDARD;

    for (name, mime, bytes) in out_files {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let dest = report_dir.join(&name);
            if std::fs::write(&dest, &bytes).is_ok() {
                saved.push(dest.to_string_lossy().to_string());
            }
        }
        files_json.push(json!({
            "name": name,
            "mime": mime,
            "b64": b64.encode(&bytes),
            "bytes": bytes.len(),
        }));
    }

    json!({
        "id": rid,
        "ok": true,
        "files": files_json,
        "saved": saved,
        "saved_dir": report_dir.to_string_lossy().to_string(),
        "warnings": warnings,
        "errors": [],
        "elapsed_s": elapsed(),
    })
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn s_val<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("")
}

fn f_val(v: &Value, k: &str) -> f64 {
    v.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0)
}

fn opt_f(v: &Value, k: &str) -> String {
    match v.get(k).and_then(|x| x.as_f64()) {
        Some(n) if n.is_finite() => format!("{n:.3}"),
        _ => "—".to_string(),
    }
}

fn build_summary_csv(payload: &Value) -> String {
    let mut lines = vec![
        "id,source,hemisphere,pair,stim_rate_hz,duration_s,rms_uv,beta_db,beta_peak_hz,ftg_db,ftg_peak_hz,ftg_beta_db_diff".to_string()
    ];
    if let Some(recs) = payload.get("recordings").and_then(|v| v.as_array()) {
        for r in recs {
            let bs = r.get("band_stats").unwrap_or(&Value::Null);
            lines.push(format!(
                "{},{},{},{},{:.1},{:.2},{:.3},{:.2},{:.2},{:.2},{:.2},{:.2}",
                s_val(r, "id"),
                s_val(r, "source"),
                s_val(r, "hemisphere"),
                s_val(r, "pair"),
                f_val(r, "stim_rate_hz"),
                f_val(r, "duration_s"),
                f_val(r, "rms_uv"),
                f_val(bs, "beta_db"),
                f_val(bs, "beta_peak_hz"),
                f_val(bs, "ftg_db"),
                f_val(bs, "ftg_peak_hz"),
                f_val(bs, "ftg_beta_db_diff"),
            ));
        }
    }
    lines.join("\n")
}

fn build_gt_csv(payload: &Value) -> String {
    let mut lines = vec![
        "hemisphere,pair,stim_hz,amp_ma,n_windows,beta_supp_mean_db,beta_supp_sd,ftg_db_mean,ftg_db_sd,energy,utility_default".to_string()
    ];
    for h in ["Left", "Right"] {
        if let Some(arms) = payload
            .pointer(&format!("/game_theory/hemispheres/{h}/arms"))
            .and_then(|v| v.as_array())
        {
            for a in arms {
                let bs = f_val(a, "beta_supp_mean");
                let ft = f_val(a, "ftg_db_mean");
                let en = f_val(a, "energy");
                let u = bs - 0.6 * (ft - 2.0).max(0.0) - 0.5 * 6.0 * en;
                lines.push(format!(
                    "{},{},{:.1},{:.2},{},{:.3},{:.3},{:.3},{:.3},{:.4},{:.3}",
                    h,
                    s_val(a, "pair"),
                    f_val(a, "stim_hz"),
                    f_val(a, "amp"),
                    a.get("n").and_then(|v| v.as_u64()).unwrap_or(0),
                    bs,
                    f_val(a, "beta_supp_sd"),
                    ft,
                    f_val(a, "ftg_db_sd"),
                    en,
                    u,
                ));
            }
        }
    }
    lines.join("\n")
}

fn build_risk_csv(payload: &Value) -> String {
    let mut lines = vec![
        "hemisphere,series,target,amp_ma,seconds,VaR95,VaR99,CVaR95,CVaR99,EVT_VaR999,clusters,rate_per_s,RL60_gev".to_string()
    ];
    for h in ["Left", "Right"] {
        if let Some(series) = payload
            .pointer(&format!("/risk/hemispheres/{h}/series"))
            .and_then(|v| v.as_array())
        {
            for s in series {
                let lbl = s_val(s, "label");
                for tg in ["beta", "ftg"] {
                    if let Some(arms) = s.pointer(&format!("/targets/{tg}/arms")).and_then(|v| v.as_array()) {
                        for a in arms {
                            lines.push(format!(
                                "{},\"{}\",{},{:.2},{:.2},{:.4},{:.4},{:.4},{:.4},{},{},{:.4},{}",
                                h,
                                lbl,
                                tg,
                                f_val(a, "amp"),
                                f_val(a, "seconds"),
                                f_val(a, "VaR95"),
                                f_val(a, "VaR99"),
                                f_val(a, "CVaR95"),
                                f_val(a, "CVaR99"),
                                opt_f(a, "EVT_VaR999"),
                                a.get("clusters").and_then(|v| v.as_u64()).unwrap_or(0),
                                f_val(a, "rate"),
                                opt_f(a, "RL60_gev"),
                            ));
                        }
                    }
                }
            }
        }
    }
    lines.join("\n")
}

fn build_options_csv(payload: &Value) -> String {
    let mut lines = vec![
        "hemisphere,series,amp_ma,b_theta,b_kappa,b_halflife_ms,b_sigma,b_s,prem_call,emp_call,prem_strangle,prem_ftg,american,european_tree,adaptivity_premium".to_string()
    ];
    for h in ["Left", "Right"] {
        if let Some(series) = payload
            .pointer(&format!("/options/hemispheres/{h}/series"))
            .and_then(|v| v.as_array())
        {
            for s in series {
                let lbl = s_val(s, "label");
                if let Some(arms) = s.get("arms").and_then(|v| v.as_array()) {
                    for a in arms {
                        lines.push(format!(
                            "{},\"{}\",{:.2},{:.4},{:.3},{:.1},{:.4},{:.4},{:.5},{:.5},{:.5},{:.5},{:.5},{:.5},{:.5}",
                            h,
                            lbl,
                            f_val(a, "amp"),
                            f_val(a, "b_theta"),
                            f_val(a, "b_kappa"),
                            f_val(a, "b_halflife_ms"),
                            f_val(a, "b_sigma"),
                            f_val(a, "b_s"),
                            f_val(a, "prem_call"),
                            f_val(a, "emp_call"),
                            f_val(a, "prem_strangle"),
                            f_val(a, "prem_ftg"),
                            f_val(a, "american"),
                            f_val(a, "european_tree"),
                            f_val(a, "adaptivity_premium"),
                        ));
                    }
                }
            }
        }
    }
    lines.join("\n")
}

fn build_gsp_csv(payload: &Value) -> String {
    let mut lines = vec![
        "hemisphere,series,kind,n_nodes,fiedler_value,fiedler_breakpoint,gtv_beta,gtv_ftg,lgfe_beta,lgfe_ftg,gse_all,coherence,mean_w".to_string()
    ];
    for h in ["Left", "Right"] {
        if let Some(series) = payload
            .pointer(&format!("/weave/hemispheres/{h}/series"))
            .and_then(|v| v.as_array())
        {
            for s in series {
                let m = s.get("default_measures").unwrap_or(&Value::Null);
                lines.push(format!(
                    "{},\"{}\",{},{},{},{},{},{},{},{},{},{},{}",
                    h,
                    s_val(s, "label"),
                    s_val(s, "kind"),
                    m.get("n_nodes").and_then(|v| v.as_u64()).unwrap_or(0),
                    opt_f(m, "fiedler_value"),
                    opt_f(m, "fiedler_breakpoint"),
                    opt_f(m, "gtv_beta"),
                    opt_f(m, "gtv_ftg"),
                    opt_f(m, "lgfe_beta"),
                    opt_f(m, "lgfe_ftg"),
                    opt_f(m, "gse_all"),
                    opt_f(m, "coherence"),
                    opt_f(m, "mean_w"),
                ));
            }
        }
    }
    lines.join("\n")
}

/// Inline SVG chart of dose-response (Δβ suppression & FTG dB vs mA) for each hemisphere.
fn build_dose_response_svg(payload: &Value) -> String {
    let mut panels = String::new();
    for h in ["Left", "Right"] {
        let arms = match payload
            .pointer(&format!("/game_theory/hemispheres/{h}/arms"))
            .and_then(|v| v.as_array())
        {
            Some(a) if !a.is_empty() => a,
            _ => continue,
        };
        // Pick the stimulation rate / pair with the most amplitude steps
        let mut by_key: std::collections::BTreeMap<(String, i64), Vec<(f64, f64, f64)>> = std::collections::BTreeMap::new();
        for a in arms {
            let pair = s_val(a, "pair").to_string();
            let shz = f_val(a, "stim_hz").round() as i64;
            by_key
                .entry((pair, shz))
                .or_default()
                .push((f_val(a, "amp"), f_val(a, "beta_supp_mean"), f_val(a, "ftg_db_mean")));
        }
        let best = by_key.into_iter().max_by_key(|(_, v)| v.len());
        let Some(((pair, shz), mut pts)) = best else { continue };
        pts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        if pts.len() < 2 {
            continue;
        }
        let w = 420.0f64;
        let h_px = 180.0f64;
        let pad_l = 42.0;
        let pad_r = 18.0;
        let pad_t = 28.0;
        let pad_b = 30.0;
        let pw = w - pad_l - pad_r;
        let ph = h_px - pad_t - pad_b;
        let amax = pts.iter().map(|p| p.0).fold(0.5f64, f64::max);
        let mut ymin = pts.iter().flat_map(|p| [p.1, p.2]).fold(f64::INFINITY, f64::min);
        let mut ymax = pts.iter().flat_map(|p| [p.1, p.2]).fold(f64::NEG_INFINITY, f64::max);
        if (ymax - ymin).abs() < 1.0 {
            ymin -= 1.0;
            ymax += 1.0;
        } else {
            let pad = 0.12 * (ymax - ymin);
            ymin -= pad;
            ymax += pad;
        }
        let sx = |a: f64| pad_l + (a / amax) * pw;
        let sy = |y: f64| pad_t + ph - ((y - ymin) / (ymax - ymin)) * ph;

        let beta_pts: String = pts
            .iter()
            .map(|p| format!("{:.1},{:.1}", sx(p.0), sy(p.1)))
            .collect::<Vec<_>>()
            .join(" ");
        let ftg_pts: String = pts
            .iter()
            .map(|p| format!("{:.1},{:.1}", sx(p.0), sy(p.2)))
            .collect::<Vec<_>>()
            .join(" ");

        let mut dots = String::new();
        for p in &pts {
            let _ = write!(
                dots,
                r##"<circle cx="{:.1}" cy="{:.1}" r="3.4" fill="#171717"/><circle cx="{:.1}" cy="{:.1}" r="3.4" fill="#FA4616"/>"##,
                sx(p.0), sy(p.1), sx(p.0), sy(p.2)
            );
        }

        let zero_y = sy(0.0);
        let zero_line = if zero_y >= pad_t && zero_y <= pad_t + ph {
            format!(r##"<line x1="{pad_l}" y1="{zero_y:.1}" x2="{:.1}" y2="{zero_y:.1}" stroke="#d4d4d8" stroke-dasharray="3 3"/>"##, pad_l + pw)
        } else {
            String::new()
        };

        let _ = write!(
            panels,
            r##"<div class="svg-card">
<svg viewBox="0 0 {w} {h_px}" xmlns="http://www.w3.org/2000/svg">
  <rect x="0.5" y="0.5" width="{:.0}" height="{:.0}" rx="10" fill="#ffffff" stroke="#e4e4e7"/>
  <text x="{pad_l}" y="18" font-size="11.5" font-weight="500" fill="#171717">{h} {pair}, {shz} Hz: Δβ suppression and FTG (dB)</text>
  <line x1="{pad_l}" y1="{pad_t}" x2="{pad_l}" y2="{:.1}" stroke="#a1a1aa"/>
  <line x1="{pad_l}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#a1a1aa"/>
  {zero_line}
  <polyline fill="none" stroke="#171717" stroke-width="2" points="{beta_pts}"/>
  <polyline fill="none" stroke="#FA4616" stroke-width="2" points="{ftg_pts}"/>
  {dots}
  <text x="6" y="{:.1}" font-size="9.5" fill="#52525b">{ymax:.1}</text>
  <text x="6" y="{:.1}" font-size="9.5" fill="#52525b">{ymin:.1}</text>
  <text x="{pad_l}" y="{:.1}" font-size="9.5" fill="#52525b">0 mA</text>
  <text x="{:.1}" y="{:.1}" font-size="9.5" fill="#52525b" text-anchor="end">{amax:.1} mA</text>
  <rect x="{:.1}" y="9" width="8" height="8" rx="2" fill="#171717"/><text x="{:.1}" y="16.5" font-size="9.5" fill="#52525b">Δβ</text>
  <rect x="{:.1}" y="9" width="8" height="8" rx="2" fill="#FA4616"/><text x="{:.1}" y="16.5" font-size="9.5" fill="#52525b">FTG</text>
</svg>
</div>"##,
            w - 1.0, h_px - 1.0,
            pad_t + ph,
            pad_t + ph, pad_l + pw, pad_t + ph,
            pad_t + 8.0,
            pad_t + ph,
            h_px - 10.0,
            pad_l + pw, h_px - 10.0,
            w - 92.0, w - 81.0,
            w - 54.0, w - 43.0,
        );
    }
    if panels.is_empty() {
        String::new()
    } else {
        format!(r#"<div class="svg-grid">{panels}</div>"#)
    }
}

pub fn build_html_report(payload: &Value, req: &Value) -> String {
    let meta = payload.get("metadata").unwrap_or(&Value::Null);
    let fname = esc(s_val(meta, "file_name"));
    let dev = esc(s_val(meta, "device_name"));
    let dev_model = esc(s_val(meta, "device_model"));
    let date = esc(s_val(meta, "session_date"));
    let diag = esc(s_val(meta, "diagnosis"));
    let bat = meta
        .get("battery_pct")
        .and_then(|v| v.as_f64())
        .map(|b| format!("{b:.0}%"))
        .unwrap_or_else(|| "—".into());
    let data_ver = esc(s_val(meta, "data_version"));
    let stim_status = esc(s_val(meta, "final_stim_status"));
    let canvas_svg = req.get("canvas_svg").and_then(|v| v.as_str()).unwrap_or("");

    let recs = payload.get("recordings").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let n_stream = recs.iter().filter(|r| s_val(r, "source") == "BrainSenseTimeDomain").count();
    let n_survey = recs.len().saturating_sub(n_stream);
    let n_mont = payload.get("montage").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
    let n_groups = payload.get("groups").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);

    // Best Game-Theory arm by default utility
    let mut best_gt = ("—".to_string(), f64::NEG_INFINITY);
    for h in ["Left", "Right"] {
        if let Some(arms) = payload.pointer(&format!("/game_theory/hemispheres/{h}/arms")).and_then(|v| v.as_array()) {
            for a in arms {
                let u = f_val(a, "beta_supp_mean") - 0.6 * (f_val(a, "ftg_db_mean") - 2.0).max(0.0) - 3.0 * f_val(a, "energy");
                if u > best_gt.1 {
                    best_gt = (format!("{h} {}", s_val(a, "label")), u);
                }
            }
        }
    }
    let best_gt_str = if best_gt.1.is_finite() {
        format!("{} (U = {:.2})", esc(&best_gt.0), best_gt.1)
    } else {
        "—".into()
    };

    // Lowest CVaR99 arm (beta)
    let mut best_risk = ("—".to_string(), f64::INFINITY);
    for h in ["Left", "Right"] {
        if let Some(series) = payload.pointer(&format!("/risk/hemispheres/{h}/series")).and_then(|v| v.as_array()) {
            for s in series {
                if let Some(arms) = s.pointer("/targets/beta/arms").and_then(|v| v.as_array()) {
                    for a in arms {
                        let cv = f_val(a, "CVaR99");
                        if cv > 0.0 && cv < best_risk.1 {
                            best_risk = (format!("{h} {}", s_val(a, "label")), cv);
                        }
                    }
                }
            }
        }
    }
    let best_risk_str = if best_risk.1.is_finite() {
        format!("{} (CVaR₉₉ = {:.2})", esc(&best_risk.0), best_risk.1)
    } else {
        "—".into()
    };

    // Leads, Impedances & Groups
    let mut leads_rows = String::new();
    if let Some(leads) = payload.get("leads").and_then(|v| v.as_object()) {
        for (h, ld) in leads {
            let imp_mono = payload.pointer(&format!("/impedances/{h}/monopolar")).and_then(|v| v.as_object());
            let imp_summary = match imp_mono {
                Some(m) if !m.is_empty() => {
                    let vals: Vec<i64> = m.values().filter_map(|x| x.as_i64()).filter(|&v| v > 0).collect();
                    if vals.is_empty() {
                        "—".into()
                    } else {
                        let mn = vals.iter().copied().min().unwrap_or(0);
                        let mx = vals.iter().copied().max().unwrap_or(0);
                        format!("{mn}–{mx} Ω ({} contacts)", vals.len())
                    }
                }
                _ => "—".into(),
            };
            let _ = write!(
                leads_rows,
                "<tr><td><strong>{}</strong></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                esc(h),
                esc(s_val(ld, "model")),
                esc(s_val(ld, "target")),
                if ld.get("directional").and_then(|v| v.as_bool()).unwrap_or(false) { "8, directional" } else { "4 rings" },
                esc(&imp_summary),
            );
        }
    }

    let mut group_rows = String::new();
    if let Some(groups) = payload.get("groups").and_then(|v| v.as_array()) {
        for g in groups {
            let active_badge = if g.get("active").and_then(|v| v.as_bool()).unwrap_or(false) {
                r#"<span class="in-use">In use</span>"#
            } else {
                "Not in use"
            };
            let mut hemi_desc = Vec::new();
            if let Some(hm) = g.get("hemispheres").and_then(|v| v.as_object()) {
                for (h, p) in hm {
                    hemi_desc.push(format!(
                        "{}: {:.1} mA · {:.0} µs · {:.0} Hz (sense {})",
                        h,
                        f_val(p, "total_ma"),
                        f_val(p, "pw_us"),
                        f_val(p, "rate_hz"),
                        if s_val(p, "sensing_pair").is_empty() { "—" } else { s_val(p, "sensing_pair") }
                    ));
                }
            }
            let _ = write!(
                group_rows,
                "<tr><td>{}</td><td>{}</td><td>{}</td><td class=\"mono\">{:.1} Hz</td><td>{}</td></tr>",
                esc(s_val(g, "stage")),
                esc(s_val(g, "group_id")),
                active_badge,
                f_val(g, "rate_hz"),
                esc(&hemi_desc.join(" · ")),
            );
        }
    }

    // Recordings spectral table
    let mut rec_rows = String::new();
    for r in recs.iter().take(48) {
        let bs = r.get("band_stats").unwrap_or(&Value::Null);
        let _ = write!(
            rec_rows,
            "<tr><td>{}</td><td>{}</td><td class=\"mono\">{}</td><td class=\"mono\">{:.1} Hz</td><td class=\"mono\">{:.1} s</td><td class=\"mono\">{:.2} µV</td><td class=\"mono\">{:.2} dB ({:.1} Hz)</td><td class=\"mono\">{:.2} dB ({:.1} Hz)</td><td class=\"mono\">{:+.2} dB</td></tr>",
            esc(s_val(r, "label")),
            esc(s_val(r, "hemisphere")),
            esc(s_val(r, "pair")),
            f_val(r, "stim_rate_hz"),
            f_val(r, "duration_s"),
            f_val(r, "rms_uv"),
            f_val(bs, "beta_db"),
            f_val(bs, "beta_peak_hz"),
            f_val(bs, "ftg_db"),
            f_val(bs, "ftg_peak_hz"),
            f_val(bs, "ftg_beta_db_diff"),
        );
    }

    // Game Theory
    let mut gt_rows = String::new();
    for h in ["Left", "Right"] {
        if let Some(arms) = payload.pointer(&format!("/game_theory/hemispheres/{h}/arms")).and_then(|v| v.as_array()) {
            let mut scored: Vec<(&Value, f64)> = arms
                .iter()
                .map(|a| {
                    let u = f_val(a, "beta_supp_mean") - 0.6 * (f_val(a, "ftg_db_mean") - 2.0).max(0.0) - 3.0 * f_val(a, "energy");
                    (a, u)
                })
                .collect();
            scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            for (rank, (a, u)) in scored.into_iter().take(8).enumerate() {
                let _ = write!(
                    gt_rows,
                    "<tr><td>{}</td><td class=\"mono\">{}</td><td>{}</td><td class=\"mono\">{:.2} mA</td><td class=\"mono\">{}</td><td class=\"mono\">{:+.2} ± {:.2}</td><td class=\"mono\">{:+.2} ± {:.2}</td><td class=\"mono\">{:.3}</td><td class=\"mono\"><strong>{:+.2}</strong></td></tr>",
                    h,
                    rank + 1,
                    esc(s_val(a, "label")),
                    f_val(a, "amp"),
                    a.get("n").and_then(|v| v.as_u64()).unwrap_or(0),
                    f_val(a, "beta_supp_mean"),
                    f_val(a, "beta_supp_sd"),
                    f_val(a, "ftg_db_mean"),
                    f_val(a, "ftg_db_sd"),
                    f_val(a, "energy"),
                    u,
                );
            }
        }
    }

    // Tail-Risk EVT
    let mut risk_rows = String::new();
    let mut bt_rows = String::new();
    for h in ["Left", "Right"] {
        if let Some(series) = payload.pointer(&format!("/risk/hemispheres/{h}/series")).and_then(|v| v.as_array()) {
            for s in series {
                for tg in ["beta", "ftg"] {
                    if let Some(tm) = s.pointer(&format!("/targets/{tg}")) {
                        let r1 = tm.pointer("/rate/1").and_then(|v| v.as_f64()).unwrap_or(0.0);
                        let _ = write!(
                            risk_rows,
                            "<tr><td>{}</td><td>{}</td><td>{}</td><td class=\"mono\">{:.3}</td><td class=\"mono\">{:.3}</td><td class=\"mono\">{:.3}</td><td class=\"mono\">{:.3}</td><td class=\"mono\">{:.3}</td><td class=\"mono\">{:.3}</td><td class=\"mono\">{:+.3}</td></tr>",
                            h,
                            esc(s_val(s, "label")),
                            tg.to_uppercase(),
                            f_val(tm, "u"),
                            f_val(tm, "xi0"),
                            f_val(tm, "sigma0"),
                            f_val(tm, "lam0"),
                            f_val(tm, "theta0"),
                            f_val(tm, "gev_xi"),
                            r1,
                        );
                    }
                }
            }
        }
        if let Some(bts) = payload.pointer(&format!("/risk/hemispheres/{h}/backtest")).and_then(|v| v.as_array()) {
            for b in bts.iter().take(12) {
                let _ = write!(
                    bt_rows,
                    "<tr><td>{}</td><td>{}</td><td>{}</td><td class=\"mono\">{:.2}</td><td>{}</td><td class=\"mono\">{} / {:.1}</td><td class=\"mono\">{}</td></tr>",
                    h,
                    esc(s_val(b, "series")),
                    esc(s_val(b, "target")).to_uppercase(),
                    f_val(b, "alpha"),
                    esc(s_val(b, "method")),
                    b.get("breaches").and_then(|v| v.as_u64()).unwrap_or(0),
                    f_val(b, "expected"),
                    opt_f(b, "kupiec_p"),
                );
            }
        }
    }

    // Real Options & Log-OU
    let mut opt_rows = String::new();
    for h in ["Left", "Right"] {
        if let Some(series) = payload.pointer(&format!("/options/hemispheres/{h}/series")).and_then(|v| v.as_array()) {
            for s in series {
                if let Some(arms) = s.get("arms").and_then(|v| v.as_array()) {
                    for a in arms.iter().take(4) {
                        let _ = write!(
                            opt_rows,
                            "<tr><td>{}</td><td>{}</td><td class=\"mono\">{:.2} mA</td><td class=\"mono\">{:.3}</td><td class=\"mono\">{:.2}</td><td class=\"mono\">{:.0} ms</td><td class=\"mono\">{:.4}</td><td class=\"mono\">{:.4}</td><td class=\"mono\">{:.4}</td><td class=\"mono\"><strong>{:.4}</strong></td></tr>",
                            h,
                            esc(s_val(s, "label")),
                            f_val(a, "amp"),
                            f_val(a, "b_theta"),
                            f_val(a, "b_kappa"),
                            f_val(a, "b_halflife_ms"),
                            f_val(a, "prem_call"),
                            f_val(a, "emp_call"),
                            f_val(a, "american"),
                            f_val(a, "adaptivity_premium"),
                        );
                    }
                }
            }
        }
    }

    // Graph Signal Processing
    let mut gsp_rows = String::new();
    for h in ["Left", "Right"] {
        if let Some(series) = payload.pointer(&format!("/weave/hemispheres/{h}/series")).and_then(|v| v.as_array()) {
            for s in series {
                let m = s.get("default_measures").unwrap_or(&Value::Null);
                let _ = write!(
                    gsp_rows,
                    "<tr><td>{}</td><td>{}</td><td class=\"mono\">{}</td><td class=\"mono\">{}</td><td class=\"mono\">{}</td><td class=\"mono\">{}</td><td class=\"mono\">{}</td><td class=\"mono\">{}</td><td class=\"mono\">{}</td><td class=\"mono\">{}</td></tr>",
                    h,
                    esc(s_val(s, "label")),
                    m.get("n_nodes").and_then(|v| v.as_u64()).unwrap_or(0),
                    opt_f(m, "fiedler_value"),
                    opt_f(m, "fiedler_breakpoint"),
                    opt_f(m, "gtv_beta"),
                    opt_f(m, "gtv_ftg"),
                    opt_f(m, "lgfe_beta"),
                    opt_f(m, "gse_all"),
                    opt_f(m, "coherence"),
                );
            }
        }
    }

    // References grouped by pipeline
    let mut ref_html = String::new();
    let mut cur_pipe = "";
    for r in REFERENCES {
        if r.pipeline != cur_pipe {
            if !cur_pipe.is_empty() {
                ref_html.push_str("</ol>");
            }
            cur_pipe = r.pipeline;
            let _ = write!(ref_html, "<h3>{}</h3><ol class=\"ref-list\">", esc(cur_pipe));
        }
        let doi_link = if r.doi.is_empty() {
            String::new()
        } else {
            format!(r#" <a href="https://doi.org/{0}" target="_blank" rel="noopener">doi:{0}</a>"#, esc(r.doi))
        };
        let _ = write!(
            ref_html,
            "<li><b>{}</b>{} ({}). {}. {}.{} <span class=\"ref-note\">{}</span></li>",
            r.id,
            esc(r.authors),
            r.year,
            esc(r.title),
            esc(r.venue),
            doi_link,
            esc(r.note),
        );
    }
    if !cur_pipe.is_empty() {
        ref_html.push_str("</ol>");
    }

    let dose_svg = build_dose_response_svg(payload);
    let canvas_block = if canvas_svg.is_empty() {
        String::new()
    } else {
        format!(r#"<section><h2>Canvas</h2><div class="canvas">{canvas_svg}</div></section>"#)
    };

    let lockup = include_str!("../assets/lockup.svg");
    let version = env!("CARGO_PKG_VERSION");

    format!(
        r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>FixelField report: {fname}</title>
<style>
  @font-face {{ font-family: "IBM Plex Sans"; src: local("IBM Plex Sans"), url("/fonts/IBMPlexSans-Regular.woff2") format("woff2"); font-weight: 400; }}
  @font-face {{ font-family: "IBM Plex Sans"; src: local("IBM Plex Sans Medium"), url("/fonts/IBMPlexSans-Medium.woff2") format("woff2"); font-weight: 500; }}
  @font-face {{ font-family: "IBM Plex Mono"; src: local("IBM Plex Mono"), url("/fonts/IBMPlexMono-Regular.woff2") format("woff2"); font-weight: 400; }}
  @page {{ size: A4 landscape; margin: 14mm; }}
  * {{ box-sizing: border-box; }}
  body {{ margin: 0; padding: 40px 32px 64px; background: #ffffff; color: #171717; font: 400 13px/20px "IBM Plex Sans", "Helvetica Neue", Arial, sans-serif; -webkit-print-color-adjust: exact; print-color-adjust: exact; }}
  .page {{ max-width: 1080px; margin: 0 auto; }}
  strong {{ font-weight: 500; }}
  header {{ display: flex; justify-content: space-between; align-items: center; gap: 24px; padding-bottom: 24px; border-bottom: 1px solid #e4e4e7; }}
  header svg {{ display: block; }}
  header span {{ color: #55555a; }}
  h1 {{ margin: 32px 0 4px; font-size: 24px; font-weight: 500; line-height: 32px; overflow-wrap: anywhere; }}
  .meta {{ margin: 0; color: #55555a; }}
  .facts {{ display: grid; grid-template-columns: repeat(4, 1fr); gap: 24px; margin: 28px 0 0; padding: 16px 0; border-top: 1px solid #e4e4e7; border-bottom: 1px solid #e4e4e7; }}
  .facts dt {{ color: #55555a; }}
  .facts dd {{ margin: 2px 0 0; font-size: 14px; font-weight: 500; }}
  section {{ margin-top: 40px; }}
  h2 {{ display: flex; justify-content: space-between; align-items: baseline; gap: 16px; margin: 0 0 4px; font-size: 16px; font-weight: 500; line-height: 24px; }}
  h2 span {{ font-size: 12px; font-weight: 400; color: #55555a; white-space: nowrap; }}
  h3 {{ margin: 24px 0 4px; font-size: 13px; font-weight: 500; }}
  .note {{ max-width: 780px; margin: 0 0 12px; color: #55555a; }}
  .scroll {{ overflow-x: auto; }}
  table {{ width: 100%; margin: 12px 0 20px; border-collapse: collapse; font-size: 12px; line-height: 18px; }}
  th, td {{ padding: 6px 12px 6px 0; border-bottom: 1px solid #ececee; text-align: left; vertical-align: top; }}
  th {{ border-bottom-color: #c9c9ce; font-weight: 500; color: #55555a; }}
  tr {{ break-inside: avoid; }}
  thead {{ display: table-header-group; }}
  .mono {{ font-family: "IBM Plex Mono", Consolas, monospace; font-size: 11.5px; font-variant-numeric: tabular-nums; }}
  .in-use {{ color: #b92f08; font-weight: 500; }}
  .svg-grid {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(360px, 1fr)); gap: 16px; margin: 16px 0; }}
  .svg-card svg {{ display: block; width: 100%; height: auto; }}
  .canvas {{ margin-top: 12px; border: 1px solid #e4e4e7; border-radius: 10px; overflow: hidden; }}
  .canvas svg {{ display: block; width: 100%; height: auto; }}
  .methods {{ margin: 12px 0 0; }}
  .methods dt {{ font-weight: 500; }}
  .methods dd {{ max-width: 780px; margin: 0 0 12px; color: #55555a; }}
  code {{ font-family: "IBM Plex Mono", Consolas, monospace; font-size: 11.5px; color: #171717; }}
  .notice {{ max-width: 780px; margin: 20px 0 0; padding: 12px 16px; border: 1px solid #e4e4e7; border-radius: 10px; }}
  .ref-list {{ margin: 0; padding: 0; list-style: none; }}
  .ref-list li {{ position: relative; padding: 6px 0 6px 40px; break-inside: avoid; }}
  .ref-list li > b {{ position: absolute; left: 0; font: 400 12px/20px "IBM Plex Mono", Consolas, monospace; color: #55555a; }}
  .ref-list a {{ color: #b92f08; text-decoration: none; }}
  .ref-list a:hover {{ text-decoration: underline; }}
  .ref-note {{ display: block; color: #55555a; }}
  footer {{ margin-top: 48px; padding-top: 16px; border-top: 1px solid #e4e4e7; color: #55555a; }}
  @media (max-width: 720px) {{ body {{ padding: 24px 16px 48px; }} .facts {{ grid-template-columns: 1fr 1fr; }} }}
  @media print {{ body {{ padding: 0; }} .page {{ max-width: none; }} h2, h3, .note {{ break-after: avoid; }} }}
</style>
</head>
<body>
<div class="page">
  <header>{lockup}<span>Session report</span></header>

  <h1>{fname}</h1>
  <p class="meta">{dev} {dev_model}. Session {date}. Diagnosis: {diag}. Battery {bat}. Stimulation at end of session: {stim_status}. Data version {data_ver}.</p>

  <dl class="facts">
    <div><dt>Recordings</dt><dd>{n_total} ({n_stream} streaming, {n_survey} survey)</dd></div>
    <div><dt>Sensing pairs and groups</dt><dd>{n_mont} pairs, {n_groups} groups</dd></div>
    <div><dt>Highest utility</dt><dd>{best_gt_str}</dd></div>
    <div><dt>Lowest beta tail risk</dt><dd>{best_risk_str}</dd></div>
  </dl>

  <section>
    <h2>Leads and therapy groups <span>References 1–7</span></h2>
    <div class="scroll"><table>
      <thead><tr><th>Side</th><th>Lead</th><th>Target</th><th>Contacts</th><th>Monopolar impedance</th></tr></thead>
      <tbody>{leads_rows}</tbody>
    </table></div>
    <div class="scroll"><table>
      <thead><tr><th>Stage</th><th>Group</th><th>Status</th><th>Rate</th><th>Therapy and sensing</th></tr></thead>
      <tbody>{group_rows}</tbody>
    </table></div>
  </section>

  <section>
    <h2>Beta and entrained gamma <span>References 1–12</span></h2>
    <p class="note">Welch spectra (2 s periodic Hann, 50% overlap) and STFT for streaming and survey recordings. Beta is 13–30 Hz [1–3]. Finely tuned gamma (FTG) entrained by stimulation is read at f<sub>stim</sub>/2 ± Δf [4–6]. The table lists up to 48 recordings.</p>
    {dose_svg}
    <div class="scroll"><table>
      <thead><tr><th>Recording</th><th>Side</th><th>Pair</th><th>Stim rate</th><th>Length</th><th>RMS</th><th>β power (peak)</th><th>FTG power (peak)</th><th>FTG − β</th></tr></thead>
      <tbody>{rec_rows}</tbody>
    </table></div>
  </section>

  <section>
    <h2>Game theory <span>References 13–20</span></h2>
    <p class="note">The eight highest-scoring arms on each side under U = w<sub>β</sub>Δβ − w<sub>F</sub>max(0, FTG − τ) − w<sub>E</sub>·6(a/a<sub>max</sub>)². The same arms feed the bandits [17–20], minimax and mixed Nash [13,15], Nash bargaining [14] and Stackelberg [16] figures.</p>
    <div class="scroll"><table>
      <thead><tr><th>Side</th><th>Rank</th><th>Arm</th><th>Amplitude</th><th>Windows</th><th>Δβ suppression (dB)</th><th>FTG (dB)</th><th>Energy</th><th>Utility U</th></tr></thead>
      <tbody>{gt_rows}</tbody>
    </table></div>
  </section>

  <section>
    <h2>Tail risk <span>References 21–27</span></h2>
    <p class="note">Causal RBJ 4th-order bandpass and moving-RMS envelopes, normalised to the 0 mA median [12]. Peaks over threshold (GPD) above the red line u = P90(0 mA) with runs declustering [21–25], expected shortfall CVaR<sub>99</sub> [26], shared-shape GEV block maxima [21] and a Poisson GLM for the breach rate.</p>
    <div class="scroll"><table>
      <thead><tr><th>Side</th><th>Series</th><th>Target</th><th>Red line u</th><th>GPD ξ</th><th>GPD σ</th><th>λ₀ (/s)</th><th>θ₀</th><th>GEV ξ</th><th>Rate slope (/mA)</th></tr></thead>
      <tbody>{risk_rows}</tbody>
    </table></div>
    <h3>Kupiec backtest of VaR</h3>
    <p class="note">Fitted on the first half of each series and tested on the second [27]. Up to 12 tests per side.</p>
    <div class="scroll"><table>
      <thead><tr><th>Side</th><th>Series</th><th>Target</th><th>α</th><th>Method</th><th>Breaches / expected</th><th>Kupiec p</th></tr></thead>
      <tbody>{bt_rows}</tbody>
    </table></div>
  </section>

  <section>
    <h2>Option pricing <span>References 28–32</span></h2>
    <p class="note">Ornstein–Uhlenbeck AR(1) dynamics of the log envelope (θ, κ, half-life t<sub>½</sub>) [28], Black-76 payoff values [29] and a Nelson–Ramaswamy binomial tree [30]. American minus European is the value of adapting, for beta-triggered adaptive DBS [31,32]. The table lists the first four amplitudes of each series.</p>
    <div class="scroll"><table>
      <thead><tr><th>Side</th><th>Series</th><th>Amplitude</th><th>θ<sub>β</sub></th><th>κ<sub>β</sub> (/s)</th><th>t<sub>½</sub></th><th>Black-76 call</th><th>Realised call</th><th>American</th><th>American − European</th></tr></thead>
      <tbody>{opt_rows}</tbody>
    </table></div>
  </section>

  <section>
    <h2>Graph signal processing <span>References 33–38</span></h2>
    <p class="note">RBF similarity graph (σ = 2.0) over log<sub>10</sub> Welch spectra, one node per amplitude or sensing pair. Fiedler value λ₂ and its breakpoint [35], graph total variation (GTV), low-graph-frequency energy (LGFE) and graph spectral entropy (GSE) [33,34,36]. The phase figures use the circular resultant R [38] and Takens delay embedding [37].</p>
    <div class="scroll"><table>
      <thead><tr><th>Side</th><th>Series</th><th>Nodes</th><th>Fiedler λ₂</th><th>Breakpoint</th><th>GTV β</th><th>GTV FTG</th><th>LGFE β</th><th>GSE</th><th>Coherence</th></tr></thead>
      <tbody>{gsp_rows}</tbody>
    </table></div>
  </section>

  {canvas_block}

  <section>
    <h2>Methods and limits</h2>
    <dl class="methods">
      <dt>Spectra and phase [8–12]</dt>
      <dd>Welch PSD (2 s periodic Hann, 50% overlap, one-sided density), STFT (1 s, 75% overlap), 1/f log–log detrending to find the β peak, and zero-phase bandpass Hilbert phasors.</dd>
      <dt>Game theory [13–20]</dt>
      <dd><code>U = w_β·Δβ − w_F·max(0, FTG − τ) − w_E·6(a/a_max)²</code> over 2 s Hann windows with 0.5 s settling after each transition. Sigmoid β and hinge FTG fits, with bootstrap 10th–90th percentile bands.</dd>
      <dt>Tail risk [21–27]</dt>
      <dd>Causal 4th-order RBJ bandpass and moving-RMS ratio <code>z(t) = e(t)/median(e₀)</code> at 50 Hz, 100 ms runs declustering, GPD MLE/PWM, shared-ξ GEV on 1 s block maxima, Poisson GLM <code>log λ(a) = r₀ + r₁a</code>.</dd>
      <dt>Option pricing and graphs [28–38]</dt>
      <dd>AR(1) log-OU estimation (<code>Δt = 20 ms</code>), Black-76 expected payoffs, 60-step Nelson–Ramaswamy binomial tree, and eigendecomposition of <code>L_sym = D^(-1/2)(D−W)D^(-1/2)</code>.</dd>
    </dl>
    <p class="notice">FixelField is a research tool. The optima here are computed summaries of recorded sessions. Read them alongside the clinical examination and approved programming procedures.</p>
  </section>

  <section id="refs">
    <h2>References <span>{n_refs} papers</span></h2>
    {ref_html}
  </section>

  <footer>Made with FixelField {version}. This file holds session details from the recording, so check it before sharing.</footer>
</div>
</body>
</html>"##,
        n_total = recs.len(),
        n_refs = REFERENCES.len(),
    )
}
