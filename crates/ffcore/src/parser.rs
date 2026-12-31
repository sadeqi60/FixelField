//! Medtronic Percept JSON Parser & Signal Analysis Engine (port of `nr_parser.py`).

use crate::dsp::{
    hilbert, interp_1d, linspace_usize, mean, median, percentile, rbj_bandpass, round_n,
    round_vec, sosfiltfilt, spectrogram, unwrap_phase, welch,
};
use crate::game::format_g;
use crate::{game, options, risk, weave, FullStore, RawSignal};
use chrono::DateTime;
#[cfg(not(target_arch = "wasm32"))]
use rayon::prelude::*;
use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::f64::consts::PI;

pub const BETA_BAND: (f64, f64) = (13.0, 30.0);
pub const DEFAULT_FTG_HALF_BW: f64 = 4.0;
pub const CONTACTS_ORDER: [&str; 8] = ["0", "1a", "1b", "1c", "2a", "2b", "2c", "3"];

pub fn strip_enum(val: Option<&Value>) -> String {
    match val {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.rsplit('.').next().unwrap_or(s).to_string(),
        Some(other) => {
            let s = other.to_string();
            s.rsplit('.').next().unwrap_or(&s).to_string()
        }
    }
}

fn clean_float(val: Option<&Value>, default: f64) -> f64 {
    match val {
        Some(Value::Number(n)) => n
            .as_f64()
            .filter(|v| v.is_finite())
            .unwrap_or(default),
        Some(Value::String(s)) => s
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .unwrap_or(default),
        _ => default,
    }
}

fn token_map(tok: &str) -> Option<&'static str> {
    match tok {
        "ZERO" | "0" => Some("0"),
        "ONE" | "1" => Some("1"),
        "TWO" | "2" => Some("2"),
        "THREE" | "3" => Some("3"),
        "ONE_A" | "1A" => Some("1a"),
        "ONE_B" | "1B" => Some("1b"),
        "ONE_C" | "1C" => Some("1c"),
        "TWO_A" | "2A" => Some("2a"),
        "TWO_B" | "2B" => Some("2b"),
        "TWO_C" | "2C" => Some("2c"),
        _ => None,
    }
}

pub fn normalize_electrode(val: Option<&Value>) -> String {
    let s = strip_enum(val);
    if s.is_empty() {
        return String::new();
    }
    let low = s.to_lowercase();
    if low.contains("case") {
        return "Case".to_string();
    }
    // Check suffix like sensight_1a / electrode_2 / 0 / 1b
    let stripped = low
        .strip_prefix("sensight_")
        .or_else(|| low.strip_prefix("electrode_"))
        .unwrap_or(&low);
    let last = stripped.rsplit('_').next().unwrap_or(stripped);
    if matches!(last, "0" | "1" | "2" | "3" | "1a" | "1b" | "1c" | "2a" | "2b" | "2c") {
        return last.to_string();
    }
    let up = s.to_uppercase();
    for tok in ["ONE_A", "ONE_B", "ONE_C", "TWO_A", "TWO_B", "TWO_C", "ZERO", "THREE", "ONE", "TWO"] {
        if up == tok || up.ends_with(&format!("_{tok}")) {
            if let Some(m) = token_map(tok) {
                return m.to_string();
            }
        }
    }
    s
}

pub fn parse_pair_string(raw: &str) -> (String, String, String, String) {
    let mut s = raw.rsplit('.').next().unwrap_or(raw).to_uppercase();
    let mut hemi = String::new();
    if s.contains("LEFT") {
        hemi = "Left".to_string();
        for pat in ["_LEFT_RING", "_LEFT_SEGMENT", "LEFT_RING", "LEFT_SEGMENT", "_LEFT", "LEFT"] {
            s = s.replace(pat, "");
        }
    } else if s.contains("RIGHT") {
        hemi = "Right".to_string();
        for pat in ["_RIGHT_RING", "_RIGHT_SEGMENT", "RIGHT_RING", "RIGHT_SEGMENT", "_RIGHT", "RIGHT"] {
            s = s.replace(pat, "");
        }
    }
    for suf in ["_RING", "_SEGMENT"] {
        if let Some(st) = s.strip_suffix(suf) {
            s = st.to_string();
        }
    }
    s = s.trim_matches('_').to_string();

    let (mut e1, mut e2) = (String::new(), String::new());
    if let Some((p1, p2)) = s.split_once("_AND_") {
        e1 = token_map(p1).map(|v| v.to_string()).unwrap_or_else(|| p1.to_lowercase());
        e2 = token_map(p2).map(|v| v.to_string()).unwrap_or_else(|| p2.to_lowercase());
    } else {
        let tokens = [
            "ONE_A", "ONE_B", "ONE_C", "TWO_A", "TWO_B", "TWO_C",
            "THREE", "ZERO", "ONE", "TWO",
            "1A", "1B", "1C", "2A", "2B", "2C", "0", "1", "2", "3",
        ];
        for t1 in tokens {
            let pref = format!("{t1}_");
            if let Some(rest) = s.strip_prefix(&pref) {
                if let Some(m2) = token_map(rest) {
                    e1 = token_map(t1).unwrap_or(t1).to_string();
                    e2 = m2.to_string();
                    break;
                }
            }
        }
    }
    if e1.is_empty() {
        e1 = s.to_lowercase();
    }
    let pair_key = if e2.is_empty() {
        e1.clone()
    } else {
        format!("{e1}-{e2}")
    };
    (hemi, e1, e2, pair_key)
}

fn contacts_for_pair(e1: &str, e2: &str) -> Vec<String> {
    let mut out = Vec::new();
    for e in [e1, e2] {
        let expanded: &[&str] = match e {
            "0" => &["0"],
            "1" => &["1a", "1b", "1c"],
            "2" => &["2a", "2b", "2c"],
            "3" => &["3"],
            "" => &[],
            other => {
                if !out.iter().any(|x| x == other) {
                    out.push(other.to_string());
                }
                continue;
            }
        };
        for &c in expanded {
            if !out.iter().any(|x| x == c) {
                out.push(c.to_string());
            }
        }
    }
    out
}

fn parse_iso_seconds(ts: Option<&str>) -> f64 {
    let s = match ts {
        Some(s) if !s.is_empty() => s,
        _ => return 0.0,
    };
    DateTime::parse_from_rfc3339(s)
        .map(|dt| dt.timestamp() as f64 + dt.timestamp_subsec_nanos() as f64 * 1e-9)
        .unwrap_or(0.0)
}

fn band_metrics_from_psd(
    freqs: &[f64],
    psd: &[f64],
    beta_band: (f64, f64),
    ftg_band: (f64, f64),
) -> Value {
    let eps = 1e-12;
    let stats = |lo: f64, hi: f64| -> (f64, f64, f64) {
        let mut sum = 0.0;
        let mut cnt = 0usize;
        let mut peak_f = 0.0;
        let mut peak_p = -1.0;
        for (&f, &p_raw) in freqs.iter().zip(psd.iter()) {
            if f >= lo && f <= hi {
                let p = p_raw.max(0.0);
                sum += p;
                cnt += 1;
                if p > peak_p {
                    peak_p = p;
                    peak_f = f;
                }
            }
        }
        if cnt == 0 {
            (0.0, 0.0, 0.0)
        } else {
            (sum / cnt as f64, peak_f, peak_p.max(0.0))
        }
    };

    let (b_mean, b_peak_f, b_peak_p) = stats(beta_band.0, beta_band.1);
    let (f_mean, f_peak_f, f_peak_p) = stats(ftg_band.0, ftg_band.1);
    let (tot_mean, _, _) = stats(4.0, 100.0);
    let tot_denom = if tot_mean > 0.0 { tot_mean } else { 1.0 };

    let b_db = 10.0 * b_mean.max(eps).log10();
    let f_db = 10.0 * f_mean.max(eps).log10();
    let ratio = f_mean / b_mean.max(eps);
    let ratio_db = f_db - b_db;

    json!({
        "beta_power": round_n(b_mean, 5),
        "beta_db": round_n(b_db, 2),
        "beta_peak_hz": round_n(b_peak_f, 2),
        "beta_peak_power": round_n(b_peak_p, 5),
        "beta_rel": round_n(b_mean / tot_denom.max(eps), 4),
        "ftg_power": round_n(f_mean, 5),
        "ftg_db": round_n(f_db, 2),
        "ftg_peak_hz": round_n(f_peak_f, 2),
        "ftg_peak_power": round_n(f_peak_p, 5),
        "ftg_rel": round_n(f_mean / tot_denom.max(eps), 4),
        "ftg_beta_ratio": round_n(ratio, 4),
        "ftg_beta_db_diff": round_n(ratio_db, 2),
    })
}

fn compute_hilbert_phase(x: &[f64], fs: f64, band: (f64, f64), max_pts: usize) -> Value {
    let n = x.len();
    let nyq = 0.5 * fs;
    let lo = band.0.clamp(1.0, (nyq - 2.0).max(1.0));
    let hi = band.1.clamp(lo + 1.0, (nyq - 1.0).max(lo + 1.0));
    if n < 128 || hi <= lo {
        return json!({"re": [], "im": [], "rms": 0.0, "burst_pct": 0.0, "roundness": 0.0, "inst_hz": 0.0});
    }

    let seg_len = n.min((12.0 * fs) as usize);
    let start = (n - seg_len) / 2;
    let m = mean(&x[start..start + seg_len]);
    let seg: Vec<f64> = x[start..start + seg_len].iter().map(|&v| v - m).collect();

    let sos = rbj_bandpass(lo, hi, fs);
    let filt = sosfiltfilt(&sos, &seg);
    let z = hilbert(&filt);

    let env: Vec<f64> = z.iter().map(|c| c.norm()).collect();
    let rms = (filt.iter().map(|&v| v * v).sum::<f64>() / filt.len() as f64).sqrt() + 1e-12;
    let burst_thr = 1.25 * rms;
    let burst_pct = 100.0 * env.iter().filter(|&&e| e > burst_thr).count() as f64 / env.len() as f64;

    let raw_phase: Vec<f64> = z.iter().map(|c| c.im.atan2(c.re)).collect();
    let unwrapped = unwrap_phase(&raw_phase);
    let inst_f: Vec<f64> = unwrapped
        .windows(2)
        .map(|w| (w[1] - w[0]) * fs / (2.0 * PI))
        .filter(|&f| f >= lo * 0.5 && f <= hi * 1.5)
        .collect();
    let med_inst_f = if inst_f.is_empty() {
        0.5 * (lo + hi)
    } else {
        median(&inst_f)
    };

    // 2x2 covariance eigenvalues for roundness
    let mr = z.iter().map(|c| c.re).sum::<f64>() / z.len() as f64;
    let mi = z.iter().map(|c| c.im).sum::<f64>() / z.len() as f64;
    let mut c_rr = 0.0;
    let mut c_ii = 0.0;
    let mut c_ri = 0.0;
    for c in &z {
        let dr = c.re - mr;
        let di = c.im - mi;
        c_rr += dr * dr;
        c_ii += di * di;
        c_ri += dr * di;
    }
    let denom = (z.len() - 1).max(1) as f64;
    c_rr /= denom;
    c_ii /= denom;
    c_ri /= denom;
    let tr = c_rr + c_ii;
    let disc = ((c_rr - c_ii) * (c_rr - c_ii) + 4.0 * c_ri * c_ri).max(0.0).sqrt();
    let eig_lo = (0.5 * (tr - disc)).max(1e-12);
    let eig_hi = (0.5 * (tr + disc)).max(1e-12);
    let roundness = eig_lo / eig_hi;

    let loop_n = z.len().min((2.0 * fs) as usize);
    let s0 = if z.len() > loop_n {
        let k_peak = env
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(i, _)| i)
            .unwrap_or(0);
        k_peak.saturating_sub(loop_n / 2).min(z.len() - loop_n)
    } else {
        0
    };
    let z_loop = &z[s0..s0 + loop_n];
    let step = (z_loop.len() / max_pts.max(1)).max(1);
    let mut re_out = Vec::new();
    let mut im_out = Vec::new();
    let mut abs_sub = Vec::new();
    for c in z_loop.iter().step_by(step).take(max_pts) {
        re_out.push(round_n(c.re, 3));
        im_out.push(round_n(c.im, 3));
        abs_sub.push(c.norm());
    }
    let scale = percentile(&abs_sub, 98.0).max(1e-9);

    json!({
        "re": re_out,
        "im": im_out,
        "rms": round_n(rms, 3),
        "burst_thr": round_n(burst_thr, 3),
        "scale": round_n(scale, 3),
        "burst_pct": round_n(burst_pct, 1),
        "roundness": round_n(roundness, 3),
        "inst_hz": round_n(med_inst_f, 2),
    })
}

fn analyze_time_domain(
    raw: &[f64],
    fs: f64,
    stim_rate_hz: f64,
    ftg_half_bw: f64,
    amp_timeline: Option<(&[f64], &[f64])>,
) -> Map<String, Value> {
    let mut out = Map::new();
    let n = raw.len();
    if n < 32 {
        return out;
    }
    let dur_s = n as f64 / fs.max(1.0);
    let m = mean(raw);
    let x_dc: Vec<f64> = raw.iter().map(|&v| v - m).collect();
    let rms_uv = (x_dc.iter().map(|&v| v * v).sum::<f64>() / n as f64).sqrt();

    let ftg_center = if stim_rate_hz > 0.0 { stim_rate_hz / 2.0 } else { 72.5 };
    let ftg_band = (
        (ftg_center - ftg_half_bw).max(35.0),
        (ftg_center + ftg_half_bw).min(fs / 2.0 - 2.0),
    );

    // 1) Downsampled min-max trace
    let n_bins = n.min(320);
    let (t_trace, y_min, y_max, y_mean) = if n > n_bins {
        let edges = linspace_usize(0, n, n_bins + 1);
        let mut tt = Vec::with_capacity(n_bins);
        let mut ymin = Vec::with_capacity(n_bins);
        let mut ymax = Vec::with_capacity(n_bins);
        let mut ymean = Vec::with_capacity(n_bins);
        for i in 0..n_bins {
            let i0 = edges[i];
            let i1 = edges[i + 1].max(i0 + 1).min(n);
            let seg = &x_dc[i0..i1];
            tt.push(0.5 * (i0 + i1) as f64 / fs);
            ymin.push(seg.iter().copied().fold(f64::INFINITY, f64::min));
            ymax.push(seg.iter().copied().fold(f64::NEG_INFINITY, f64::max));
            ymean.push(mean(seg));
        }
        (tt, ymin, ymax, ymean)
    } else {
        (
            (0..n).map(|i| i as f64 / fs).collect(),
            x_dc.clone(),
            x_dc.clone(),
            x_dc.clone(),
        )
    };

    // 2) Welch PSD
    let nperseg = n.min((fs * 2.0) as usize).max(32).min(n);
    let (freqs, psd) = welch(&x_dc, fs, nperseg, nperseg / 2);
    let f_cap = 120.0f64.min(fs / 2.0);
    let mut freqs_c = Vec::new();
    let mut psd_c = Vec::new();
    let mut psd_db = Vec::new();
    for (&f, &p) in freqs.iter().zip(psd.iter()) {
        if f <= f_cap {
            freqs_c.push(f);
            psd_c.push(p);
            psd_db.push(10.0 * p.max(1e-12).log10());
        }
    }
    let band_stats = band_metrics_from_psd(&freqs_c, &psd_c, BETA_BAND, ftg_band);

    // 3) STFT Spectrogram
    let stft_nperseg = n.min((fs as usize).max(64));
    let stft_noverlap = (stft_nperseg as f64 * 0.75) as usize;
    let (sf_all, st, sxx_all) = spectrogram(&x_dc, fs, stft_nperseg, stft_noverlap);
    let sf_cap = 115.0f64.min(fs / 2.0);
    let mut sf = Vec::new();
    let mut sxx: Vec<Vec<f64>> = Vec::new();
    let mut sxx_db: Vec<Vec<f64>> = Vec::new();
    for (row_i, &f) in sf_all.iter().enumerate() {
        if f <= sf_cap {
            sf.push(f);
            let row = &sxx_all[row_i];
            sxx.push(row.clone());
            sxx_db.push(row.iter().map(|&p| 10.0 * p.max(1e-12).log10()).collect());
        }
    }

    let n_st = st.len();
    let b_rows: Vec<usize> = sf
        .iter()
        .enumerate()
        .filter(|(_, &f)| f >= BETA_BAND.0 && f <= BETA_BAND.1)
        .map(|(i, _)| i)
        .collect();
    let f_rows: Vec<usize> = sf
        .iter()
        .enumerate()
        .filter(|(_, &f)| f >= ftg_band.0 && f <= ftg_band.1)
        .map(|(i, _)| i)
        .collect();

    let mut beta_env_db = vec![-120.0f64; n_st];
    let mut ftg_env_db = vec![-120.0f64; n_st];
    for ti in 0..n_st {
        if !b_rows.is_empty() {
            let b_m = b_rows.iter().map(|&fi| sxx[fi][ti]).sum::<f64>() / b_rows.len() as f64;
            beta_env_db[ti] = 10.0 * b_m.max(1e-12).log10();
        }
        if !f_rows.is_empty() {
            let f_m = f_rows.iter().map(|&fi| sxx[fi][ti]).sum::<f64>() / f_rows.len() as f64;
            ftg_env_db[ti] = 10.0 * f_m.max(1e-12).log10();
        }
    }

    let target_t = n_st.min(56);
    let target_f = sf.len().min(44);
    let t_idx = linspace_usize(0, n_st, target_t + 1);
    let f_idx = linspace_usize(0, sf.len(), target_f + 1);
    let mut spec_t = Vec::with_capacity(target_t);
    let mut spec_f = Vec::with_capacity(target_f);
    let mut spec_grid = vec![vec![0.0f64; target_t]; target_f];
    let mut flat_grid = Vec::with_capacity(target_f * target_t);

    for ti in 0..target_t {
        let t0 = t_idx[ti];
        let t1 = t_idx[ti + 1].max(t0 + 1).min(n_st);
        spec_t.push(mean(&st[t0..t1]));
    }
    for fi in 0..target_f {
        let f0 = f_idx[fi];
        let f1 = f_idx[fi + 1].max(f0 + 1).min(sf.len());
        spec_f.push(mean(&sf[f0..f1]));
        for ti in 0..target_t {
            let t0 = t_idx[ti];
            let t1 = t_idx[ti + 1].max(t0 + 1).min(n_st);
            let mut sum = 0.0;
            let mut cnt = 0usize;
            for r in f0..f1 {
                for c in t0..t1 {
                    sum += sxx_db[r][c];
                    cnt += 1;
                }
            }
            let val = if cnt > 0 { sum / cnt as f64 } else { -120.0 };
            spec_grid[fi][ti] = round_n(val, 1);
            flat_grid.push(val);
        }
    }

    let env_step = (n_st / 90).max(1);
    let env_t: Vec<f64> = st.iter().step_by(env_step).copied().collect();
    let env_b: Vec<f64> = beta_env_db.iter().step_by(env_step).copied().collect();
    let env_f: Vec<f64> = ftg_env_db.iter().step_by(env_step).copied().collect();

    // 4) Amplitude-step dose-response
    let mut amp_steps = Vec::new();
    let mut amp_curve_t = Vec::new();
    let mut amp_curve_ma = Vec::new();
    if let Some((at_arr, am_arr)) = amp_timeline {
        if !at_arr.is_empty() && !am_arr.is_empty() {
            let a_step = (at_arr.len() / 240).max(1);
            amp_curve_t = at_arr.iter().step_by(a_step).map(|&v| round_n(v, 2)).collect();
            amp_curve_ma = am_arr.iter().step_by(a_step).map(|&v| round_n(v, 2)).collect();

            let st_amps: Vec<f64> = st
                .iter()
                .map(|&t| round_n(interp_1d(t, at_arr, am_arr), 1))
                .collect();
            let unique_keys: BTreeSet<i64> = st_amps.iter().map(|&a| (a * 10.0).round() as i64).collect();
            let dt_st = if st.len() > 1 { st[1] - st[0] } else { 1.0 };
            let p_idx = linspace_usize(0, sf.len().saturating_sub(1), sf.len().min(60));

            for ak in unique_keys {
                let amp_val = ak as f64 / 10.0;
                let cols: Vec<usize> = st_amps
                    .iter()
                    .enumerate()
                    .filter(|(_, &a)| (a - amp_val).abs() < 0.051)
                    .map(|(i, _)| i)
                    .collect();
                if cols.len() < 2 {
                    continue;
                }
                let step_psd: Vec<f64> = (0..sf.len())
                    .map(|fi| cols.iter().map(|&ci| sxx[fi][ci]).sum::<f64>() / cols.len() as f64)
                    .collect();
                let step_stats = band_metrics_from_psd(&sf, &step_psd, BETA_BAND, ftg_band);
                let psd_freqs_sub: Vec<f64> = p_idx.iter().map(|&i| round_n(sf[i], 2)).collect();
                let psd_db_sub: Vec<f64> = p_idx
                    .iter()
                    .map(|&i| round_n(10.0 * step_psd[i].max(1e-12).log10(), 2))
                    .collect();

                amp_steps.push(json!({
                    "amp_ma": round_n(amp_val, 2),
                    "n_win": cols.len(),
                    "dur_s": round_n(cols.len() as f64 * dt_st, 1),
                    "beta_db": step_stats["beta_db"],
                    "ftg_db": step_stats["ftg_db"],
                    "beta_power": step_stats["beta_power"],
                    "ftg_power": step_stats["ftg_power"],
                    "ftg_beta_ratio": step_stats["ftg_beta_ratio"],
                    "ftg_beta_db_diff": step_stats["ftg_beta_db_diff"],
                    "psd_freqs": psd_freqs_sub,
                    "psd_db": psd_db_sub,
                }));
            }
        }
    }

    // 5) Hilbert phase portraits
    let phase_beta = compute_hilbert_phase(&x_dc, fs, BETA_BAND, 200);
    let phase_ftg = compute_hilbert_phase(&x_dc, fs, ftg_band, 200);

    let vmin = percentile(&flat_grid, 5.0);
    let mut vmax = percentile(&flat_grid, 98.0);
    if !vmax.is_finite() || !vmin.is_finite() || vmax <= vmin + 1e-6 {
        vmax = if vmin.is_finite() { vmin + 1.0 } else { 1.0 };
    }
    let vmin = if vmin.is_finite() { vmin } else { 0.0 };

    out.insert("n_samples".into(), json!(n));
    out.insert("fs_hz".into(), json!(fs));
    out.insert("duration_s".into(), json!(round_n(dur_s, 2)));
    out.insert("rms_uv".into(), json!(round_n(rms_uv, 3)));
    out.insert("stim_rate_hz".into(), json!(round_n(stim_rate_hz, 2)));
    out.insert("beta_band".into(), json!([BETA_BAND.0, BETA_BAND.1]));
    out.insert("ftg_center_hz".into(), json!(round_n(ftg_center, 2)));
    out.insert("ftg_band".into(), json!([round_n(ftg_band.0, 2), round_n(ftg_band.1, 2)]));
    out.insert("band_stats".into(), band_stats);
    out.insert("trace".into(), json!({
        "t": round_vec(&t_trace, 2),
        "min": round_vec(&y_min, 2),
        "max": round_vec(&y_max, 2),
        "mean": round_vec(&y_mean, 2),
    }));
    out.insert("amp_curve".into(), json!({
        "t": amp_curve_t,
        "ma": amp_curve_ma,
    }));
    out.insert("psd".into(), json!({
        "freqs": round_vec(&freqs_c, 2),
        "db": round_vec(&psd_db, 2),
        "power": round_vec(&psd_c, 5),
    }));
    out.insert("spectrogram".into(), json!({
        "t": round_vec(&spec_t, 2),
        "f": round_vec(&spec_f, 2),
        "db": spec_grid,
        "vmin": round_n(vmin, 1),
        "vmax": round_n(vmax, 1),
    }));
    out.insert("envelope".into(), json!({
        "t": round_vec(&env_t, 2),
        "beta_db": round_vec(&env_b, 2),
        "ftg_db": round_vec(&env_f, 2),
    }));
    out.insert("amp_steps".into(), Value::Array(amp_steps));
    out.insert("phase".into(), json!({
        "beta": phase_beta,
        "ftg": phase_ftg,
    }));
    out
}

pub fn parse_percept_value(file_name: &str, d: &Value, ftg_half_bw: f64) -> FullStore {
    let empty_obj = json!({});
    let pat_f = d
        .get("PatientInformation")
        .and_then(|p| p.get("Final").or_else(|| p.get("Initial")))
        .unwrap_or(&empty_obj);
    let dev_f = d
        .get("DeviceInformation")
        .and_then(|p| p.get("Final").or_else(|| p.get("Initial")))
        .unwrap_or(&empty_obj);
    let bat = d.get("BatteryInformation").unwrap_or(&empty_obj);
    let stim = d.get("Stimulation").unwrap_or(&empty_obj);

    let p_first = pat_f.get("PatientFirstName").and_then(|v| v.as_str()).unwrap_or("");
    let p_last = pat_f.get("PatientLastName").and_then(|v| v.as_str()).unwrap_or("");
    let p_lbl = format!(
        "{}.{}.",
        p_first.chars().next().map(|c| c.to_string()).unwrap_or_default(),
        p_last.chars().next().map(|c| c.to_string()).unwrap_or_default()
    );
    let patient_label = if p_lbl.trim_matches('.').is_empty() {
        "De-ID".to_string()
    } else {
        p_lbl
    };

    let top_keys: Vec<String> = d
        .as_object()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();

    let metadata = json!({
        "file_name": file_name,
        "data_version": d.get("DataVersion").and_then(|v| v.as_str()).unwrap_or(""),
        "session_date": d.get("SessionDate").and_then(|v| v.as_str()).unwrap_or(""),
        "session_end_date": d.get("SessionEndDate").and_then(|v| v.as_str()).unwrap_or(""),
        "timezone": d.get("ProgrammerTimezone").and_then(|v| v.as_str()).unwrap_or(""),
        "programmer_version": d.get("ProgrammerVersion").and_then(|v| v.as_str()).unwrap_or(""),
        "diagnosis": strip_enum(pat_f.get("Diagnosis")),
        "patient_gender": strip_enum(pat_f.get("PatientGender")),
        "patient_label": patient_label,
        "device_name": dev_f.get("Neurostimulator").and_then(|v| v.as_str()).unwrap_or("Percept"),
        "device_model": dev_f.get("NeurostimulatorModel").and_then(|v| v.as_str()).unwrap_or(""),
        "device_location": strip_enum(dev_f.get("NeurostimulatorLocation")),
        "implant_date": dev_f.get("ImplantDate").and_then(|v| v.as_str()).unwrap_or(""),
        "battery_pct": bat.get("BatteryPercentage").cloned().unwrap_or(Value::Null),
        "battery_status": strip_enum(bat.get("BatteryStatus")),
        "eri_date": bat.get("ERIDate").and_then(|v| v.as_str()).unwrap_or(""),
        "initial_stim_status": strip_enum(stim.get("InitialStimStatus")),
        "final_stim_status": strip_enum(stim.get("FinalStimStatus")),
        "top_level_keys": top_keys,
    });

    // 2. Leads
    let leads_raw = d
        .get("LeadConfiguration")
        .and_then(|l| l.get("Final").or_else(|| l.get("Initial")))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut leads = Map::new();
    for ld in &leads_raw {
        let hemi = strip_enum(ld.get("Hemisphere"));
        if hemi.is_empty() {
            continue;
        }
        let model = strip_enum(ld.get("Model"));
        let is_dir = model.contains("33005") || model.contains("33015") || model.to_uppercase().contains("SENSIGHT");
        let contacts: Vec<&str> = if is_dir {
            CONTACTS_ORDER.to_vec()
        } else {
            vec!["0", "1", "2", "3"]
        };
        leads.insert(
            hemi.clone(),
            json!({
                "hemisphere": hemi,
                "model": model,
                "directional": is_dir,
                "target": strip_enum(ld.get("LeadLocation")).to_uppercase(),
                "electrode_ports": strip_enum(ld.get("ElectrodeNumber")),
                "tip_offset": strip_enum(ld.get("TipOffset")),
                "orientation_deg": clean_float(ld.get("OrientationInDegrees"), 0.0),
                "contacts": contacts,
            }),
        );
    }

    // 3. Therapy Groups
    let mut groups_out = Vec::new();
    let mut default_stim_rate = 145.0f64;
    for stage in ["Final", "Initial"] {
        let stage_groups = d
            .get("Groups")
            .and_then(|g| g.get(stage))
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        for g in &stage_groups {
            let gid = strip_enum(g.get("GroupId"));
            let active = g.get("ActiveGroup").and_then(|v| v.as_bool()).unwrap_or(false);
            let ps = g.get("ProgramSettings").unwrap_or(&empty_obj);
            let rate = clean_float(ps.get("RateInHertz"), 0.0);
            let mut hemi_progs = Map::new();

            if let Some(scs) = ps.get("SensingChannel").and_then(|v| v.as_array()) {
                for sc in scs {
                    let h = strip_enum(sc.get("HemisphereLocation"));
                    let r_hz = clean_float(sc.get("RateInHertz"), rate);
                    if active && stage == "Final" && r_hz > 0.0 {
                        default_stim_rate = r_hz;
                    }
                    let ss = sc.get("SensingSetup").unwrap_or(&empty_obj);
                    let ch_raw = ss
                        .get("ChannelSignalResult")
                        .and_then(|c| c.get("Channel"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let (_, _, _, pkey) = if !ch_raw.is_empty() {
                        parse_pair_string(ch_raw)
                    } else {
                        (String::new(), String::new(), String::new(), String::new())
                    };
                    let mut elecs = Vec::new();
                    let mut total_ma = 0.0;
                    if let Some(ess) = sc.get("ElectrodeState").and_then(|v| v.as_array()) {
                        for es in ess {
                            let cn = normalize_electrode(es.get("Electrode"));
                            let pol = strip_enum(es.get("ElectrodeStateResult"));
                            let ma = clean_float(es.get("ElectrodeAmplitudeInMilliAmps"), 0.0);
                            if pol == "Negative" {
                                total_ma += ma;
                            }
                            elecs.push(json!({
                                "contact": cn,
                                "polarity": pol,
                                "ma": round_n(ma, 2),
                                "fraction64": es.get("ElectrodeFractionOf64").cloned().unwrap_or(Value::Null),
                            }));
                        }
                    }
                    hemi_progs.insert(
                        h.clone(),
                        json!({
                            "hemisphere": h,
                            "rate_hz": round_n(r_hz, 1),
                            "ftg_center_hz": if r_hz > 0.0 { round_n(r_hz / 2.0, 2) } else { 0.0 },
                            "pw_us": clean_float(sc.get("PulseWidthInMicroSecond"), 0.0),
                            "lower_ma": clean_float(sc.get("LowerLimitInMilliAmps"), 0.0),
                            "upper_ma": clean_float(sc.get("UpperLimitInMilliAmps"), 0.0),
                            "total_ma": round_n(total_ma, 2),
                            "sensing_pair": pkey,
                            "tracked_freq_hz": round_n(clean_float(ss.get("FrequencyInHertz"), 0.0), 2),
                            "electrodes": elecs,
                        }),
                    );
                }
            }

            for (side_key, h) in [("LeftHemisphere", "Left"), ("RightHemisphere", "Right")] {
                if !hemi_progs.contains_key(h) {
                    if let Some(pr) = ps
                        .get(side_key)
                        .and_then(|s| s.get("Programs"))
                        .and_then(|p| p.as_array())
                        .and_then(|a| a.first())
                    {
                        let r_hz = clean_float(pr.get("RateInHertz"), rate);
                        let mut elecs = Vec::new();
                        if let Some(ess) = pr.get("ElectrodeState").and_then(|v| v.as_array()) {
                            for es in ess {
                                elecs.push(json!({
                                    "contact": normalize_electrode(es.get("Electrode")),
                                    "polarity": strip_enum(es.get("ElectrodeStateResult")),
                                    "ma": round_n(clean_float(es.get("ElectrodeAmplitudeInMilliAmps"), 0.0), 2),
                                    "fraction64": es.get("ElectrodeFractionOf64").cloned().unwrap_or(Value::Null),
                                }));
                            }
                        }
                        let amp = clean_float(pr.get("AmplitudeInMilliAmps"), 0.0);
                        hemi_progs.insert(
                            h.to_string(),
                            json!({
                                "hemisphere": h,
                                "rate_hz": round_n(r_hz, 1),
                                "ftg_center_hz": if r_hz > 0.0 { round_n(r_hz / 2.0, 2) } else { 0.0 },
                                "pw_us": clean_float(pr.get("PulseWidthInMicroSecond"), 0.0),
                                "lower_ma": 0.0,
                                "upper_ma": amp,
                                "total_ma": round_n(amp, 2),
                                "sensing_pair": "",
                                "tracked_freq_hz": 0.0,
                                "electrodes": elecs,
                            }),
                        );
                    }
                }
            }

            groups_out.push(json!({
                "id": format!("{stage}_{gid}"),
                "stage": stage,
                "group_id": gid,
                "active": active,
                "rate_hz": round_n(rate, 1),
                "ftg_center_hz": if rate > 0.0 { round_n(rate / 2.0, 2) } else { 0.0 },
                "hemispheres": hemi_progs,
            }));
        }
    }

    // 4. Impedances
    let mut impedances = Map::new();
    impedances.insert("Left".into(), json!({"monopolar": {}, "bipolar": []}));
    impedances.insert("Right".into(), json!({"monopolar": {}, "bipolar": []}));
    if let Some(latest_imp) = d.get("Impedance").and_then(|v| v.as_array()).and_then(|a| a.last()) {
        if let Some(h_blocks) = latest_imp.get("Hemisphere").and_then(|v| v.as_array()) {
            for hb in h_blocks {
                let h = strip_enum(hb.get("Hemisphere"));
                let entry = impedances
                    .entry(h)
                    .or_insert_with(|| json!({"monopolar": {}, "bipolar": []}));
                let si = hb.get("SessionImpedance").unwrap_or(&empty_obj);
                if let Some(monos) = si.get("Monopolar").and_then(|v| v.as_array()) {
                    if let Some(m_map) = entry.get_mut("monopolar").and_then(|v| v.as_object_mut()) {
                        for m in monos {
                            let e1 = normalize_electrode(m.get("Electrode1"));
                            let e2 = normalize_electrode(m.get("Electrode2"));
                            let c = if e1 == "Case" { e2 } else { e1 };
                            m_map.insert(c, json!(clean_float(m.get("ResultValue"), 0.0).round() as i64));
                        }
                    }
                }
                if let Some(bips) = si.get("Bipolar").and_then(|v| v.as_array()) {
                    if let Some(b_arr) = entry.get_mut("bipolar").and_then(|v| v.as_array_mut()) {
                        for b in bips {
                            let e1 = normalize_electrode(b.get("Electrode1"));
                            let e2 = normalize_electrode(b.get("Electrode2"));
                            let pair = format!("{e1}-{e2}");
                            b_arr.push(json!({
                                "e1": e1,
                                "e2": e2,
                                "pair": pair,
                                "ohm": clean_float(b.get("ResultValue"), 0.0).round() as i64,
                            }));
                        }
                    }
                }
            }
        }
    }

    // 5. LFPMontage
    let ftg_default_band = (
        (default_stim_rate / 2.0 - ftg_half_bw).max(35.0),
        default_stim_rate / 2.0 + ftg_half_bw,
    );
    let mut montage_pairs = Vec::new();
    if let Some(items) = d.get("LFPMontage").and_then(|v| v.as_array()) {
        for item in items {
            let h = strip_enum(item.get("Hemisphere"));
            let (_, e1, e2, pkey) = parse_pair_string(
                item.get("SensingElectrodes").and_then(|v| v.as_str()).unwrap_or(""),
            );
            let f_arr: Vec<f64> = item
                .get("LFPFrequency")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().map(|x| clean_float(Some(x), 0.0)).collect())
                .unwrap_or_default();
            let m_arr: Vec<f64> = item
                .get("LFPMagnitude")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().map(|x| clean_float(Some(x), 0.0)).collect())
                .unwrap_or_default();
            let p_arr: Vec<f64> = m_arr.iter().map(|&v| v * v).collect();
            let stats = band_metrics_from_psd(&f_arr, &p_arr, BETA_BAND, ftg_default_band);
            let is_seg = pkey.contains('a') || pkey.contains('b') || pkey.contains('c');
            montage_pairs.push(json!({
                "id": format!("{h}:{pkey}"),
                "hemisphere": h,
                "e1": e1,
                "e2": e2,
                "pair": pkey,
                "contacts": contacts_for_pair(&e1, &e2),
                "kind": if is_seg { "segment" } else { "ring" },
                "peak_hz": round_n(clean_float(item.get("PeakFrequencyInHertz"), 0.0), 2),
                "peak_uv": round_n(clean_float(item.get("PeakMagnitudeInMicroVolt"), 0.0), 4),
                "artifact": strip_enum(item.get("ArtifactStatus")),
                "freqs": round_vec(&f_arr, 2),
                "mag_uv": round_vec(&m_arr, 4),
                "band_stats": stats,
            }));
        }
    }

    // 6. Recordings (BrainSenseTimeDomain + LfpMontageTimeDomain) — parallelized via rayon!
    struct BslEntry<'a> {
        ts_sec: f64,
        ch_str: String,
        fs_lfp: f64,
        snap: &'a Value,
        lfp_rows: Vec<&'a Value>,
    }
    let bsl_parsed: Vec<BslEntry> = d
        .get("BrainSenseLfp")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|b| BslEntry {
                    ts_sec: parse_iso_seconds(b.get("FirstPacketDateTime").and_then(|v| v.as_str())),
                    ch_str: b.get("Channel").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    fs_lfp: clean_float(b.get("SampleRateInHz"), 2.0),
                    snap: b.get("TherapySnapshot").unwrap_or(&empty_obj),
                    lfp_rows: b
                        .get("LfpData")
                        .and_then(|v| v.as_array())
                        .map(|a| a.iter().collect())
                        .unwrap_or_default(),
                })
                .collect()
        })
        .unwrap_or_default();

    struct RecJob {
        rec_id: String,
        source: &'static str,
        label: String,
        hemi: String,
        e1: String,
        e2: String,
        pair: String,
        contacts: Vec<String>,
        stim_contacts: Vec<String>,
        datetime: String,
        stim_rate: f64,
        pw_us: f64,
        tracked_freq: f64,
        adaptive_status: String,
        amp_min: f64,
        amp_max: f64,
        samples: Vec<f64>,
        fs: f64,
        amp_t: Vec<f64>,
        amp_ma: Vec<f64>,
    }

    let mut jobs: Vec<RecJob> = Vec::new();

    if let Some(tds) = d.get("BrainSenseTimeDomain").and_then(|v| v.as_array()) {
        for (idx_td, td) in tds.iter().enumerate() {
            let samples: Vec<f64> = td
                .get("TimeDomainData")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().map(|x| clean_float(Some(x), 0.0)).collect())
                .unwrap_or_default();
            if samples.len() < 32 {
                continue;
            }
            let fs = clean_float(td.get("SampleRateInHz"), 250.0);
            let ch_raw = td.get("Channel").and_then(|v| v.as_str()).unwrap_or("");
            let (hemi, e1, e2, pkey) = parse_pair_string(ch_raw);
            let dt_str = td
                .get("FirstPacketDateTime")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let ts_td = parse_iso_seconds(Some(&dt_str));

            let mut best_bsl: Option<&BslEntry> = None;
            let mut best_diff = 1e9f64;
            for b in &bsl_parsed {
                let hemi_match = !hemi.is_empty() && b.ch_str.to_uppercase().contains(&hemi.to_uppercase());
                if b.ch_str.contains(ch_raw) || hemi_match {
                    let diff = (b.ts_sec - ts_td).abs();
                    if diff < best_diff && diff < 15.0 {
                        best_diff = diff;
                        best_bsl = Some(b);
                    }
                }
            }

            let mut stim_rate = default_stim_rate;
            let mut pw_us = 0.0;
            let mut tracked_freq = 0.0;
            let mut stim_contacts = Vec::new();
            let mut amp_t = Vec::new();
            let mut amp_ma = Vec::new();
            let mut amp_min = 0.0;
            let mut amp_max = 0.0;
            let mut adaptive_status = String::new();

            if let Some(b) = best_bsl {
                let side_snap = b
                    .snap
                    .get(&hemi)
                    .or_else(|| b.snap.get("Left"))
                    .or_else(|| b.snap.get("Right"))
                    .unwrap_or(&empty_obj);
                stim_rate = clean_float(side_snap.get("RateInHertz"), default_stim_rate);
                pw_us = clean_float(side_snap.get("PulseWidthInMicroSecond"), 0.0);
                tracked_freq = clean_float(side_snap.get("FrequencyInHertz"), 0.0);
                adaptive_status = strip_enum(side_snap.get("AdaptiveTherapyStatus"));
                if let Some(ess) = side_snap.get("ElectrodeState").and_then(|v| v.as_array()) {
                    for es in ess {
                        if strip_enum(es.get("ElectrodeStateResult")) == "Negative" {
                            stim_contacts.push(normalize_electrode(es.get("Electrode")));
                        }
                    }
                }
                if !b.lfp_rows.is_empty() {
                    let t0_ms = clean_float(b.lfp_rows[0].get("TicksInMs"), 0.0);
                    let max_t = samples.len() as f64 / fs + 5.0;
                    for (row_i, row) in b.lfp_rows.iter().enumerate() {
                        let side_obj = row
                            .get(&hemi)
                            .or_else(|| row.get("Left"))
                            .or_else(|| row.get("Right"))
                            .unwrap_or(&empty_obj);
                        if let Some(ma_val) = side_obj.get("mA").filter(|v| !v.is_null()) {
                            let tk = clean_float(
                                row.get("TicksInMs"),
                                t0_ms + row_i as f64 * (1000.0 / b.fs_lfp.max(1.0)),
                            );
                            let mut t_rel = (tk - t0_ms) / 1000.0;
                            if t_rel < 0.0 || t_rel > max_t {
                                t_rel = row_i as f64 / b.fs_lfp.max(1.0);
                            }
                            amp_t.push(t_rel);
                            amp_ma.push(clean_float(Some(ma_val), 0.0));
                        }
                    }
                    if !amp_ma.is_empty() {
                        amp_min = round_n(amp_ma.iter().copied().fold(f64::INFINITY, f64::min), 2);
                        amp_max = round_n(amp_ma.iter().copied().fold(f64::NEG_INFINITY, f64::max), 2);
                    }
                }
            }

            let shz_int = stim_rate.round() as i64;
            let rec_id = format!("stream_{idx_td}_{hemi}_{pkey}_{shz_int}Hz");
            let mut label = format!("{hemi} {pkey} · {shz_int} Hz");
            if amp_max > amp_min {
                label.push_str(&format!(" ({}–{} mA)", format_g(amp_min), format_g(amp_max)));
            } else if amp_max > 0.0 {
                label.push_str(&format!(" ({} mA)", format_g(amp_max)));
            }

            jobs.push(RecJob {
                rec_id,
                source: "BrainSenseTimeDomain",
                label,
                hemi,
                contacts: contacts_for_pair(&e1, &e2),
                e1,
                e2,
                pair: pkey,
                stim_contacts,
                datetime: dt_str,
                stim_rate,
                pw_us,
                tracked_freq,
                adaptive_status,
                amp_min,
                amp_max,
                samples,
                fs,
                amp_t,
                amp_ma,
            });
        }
    }

    if let Some(mtds) = d.get("LfpMontageTimeDomain").and_then(|v| v.as_array()) {
        for (idx_m, td) in mtds.iter().enumerate() {
            let samples: Vec<f64> = td
                .get("TimeDomainData")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().map(|x| clean_float(Some(x), 0.0)).collect())
                .unwrap_or_default();
            if samples.len() < 32 {
                continue;
            }
            let fs = clean_float(td.get("SampleRateInHz"), 250.0);
            let ch_raw = td.get("Channel").and_then(|v| v.as_str()).unwrap_or("");
            let (hemi, e1, e2, pkey) = parse_pair_string(ch_raw);
            let dt_str = td
                .get("FirstPacketDateTime")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let rec_id = format!("montage_{idx_m}_{hemi}_{pkey}");
            let label = format!("{hemi} {pkey} · Survey Off-Stim");

            jobs.push(RecJob {
                rec_id,
                source: "LfpMontageTimeDomain",
                label,
                hemi,
                contacts: contacts_for_pair(&e1, &e2),
                e1,
                e2,
                pair: pkey,
                stim_contacts: Vec::new(),
                datetime: dt_str,
                stim_rate: default_stim_rate,
                pw_us: 0.0,
                tracked_freq: 0.0,
                adaptive_status: "OFF_STIM_SURVEY".to_string(),
                amp_min: 0.0,
                amp_max: 0.0,
                samples,
                fs,
                amp_t: Vec::new(),
                amp_ma: Vec::new(),
            });
        }
    }

    // Run DSP analysis across all recordings (parallel on native, sequential on wasm32)
    let analyze_job = |job: RecJob| {
        let amp_tl = if !job.amp_t.is_empty() {
            Some((job.amp_t.as_slice(), job.amp_ma.as_slice()))
        } else {
            None
        };
        let mut rec_map = analyze_time_domain(&job.samples, job.fs, job.stim_rate, ftg_half_bw, amp_tl);
        rec_map.insert("id".into(), json!(job.rec_id));
        rec_map.insert("source".into(), json!(job.source));
        rec_map.insert("label".into(), json!(job.label));
        rec_map.insert("hemisphere".into(), json!(job.hemi));
        rec_map.insert("e1".into(), json!(job.e1));
        rec_map.insert("e2".into(), json!(job.e2));
        rec_map.insert("pair".into(), json!(job.pair));
        rec_map.insert("contacts".into(), json!(job.contacts));
        rec_map.insert("stim_contacts".into(), json!(job.stim_contacts));
        rec_map.insert("datetime".into(), json!(job.datetime));
        rec_map.insert("stim_rate_hz".into(), json!(round_n(job.stim_rate, 1)));
        rec_map.insert("pw_us".into(), json!(round_n(job.pw_us, 1)));
        rec_map.insert("tracked_freq_hz".into(), json!(round_n(job.tracked_freq, 2)));
        rec_map.insert("adaptive_status".into(), json!(job.adaptive_status));
        rec_map.insert("amp_range_ma".into(), json!([job.amp_min, job.amp_max]));

        let raw_sig = RawSignal {
            time_domain_uv: job.samples,
            fs_hz: job.fs,
            amp_t: job.amp_t,
            amp_ma: job.amp_ma,
        };
        (Value::Object(rec_map), job.rec_id, raw_sig)
    };
    #[cfg(not(target_arch = "wasm32"))]
    let analyzed: Vec<(Value, String, RawSignal)> = jobs.into_par_iter().map(analyze_job).collect();
    #[cfg(target_arch = "wasm32")]
    let analyzed: Vec<(Value, String, RawSignal)> = jobs.into_iter().map(analyze_job).collect();

    let mut recordings = Vec::with_capacity(analyzed.len());
    let mut raw_signals_store = HashMap::with_capacity(analyzed.len());
    for (rec_val, rec_id, raw_sig) in analyzed {
        recordings.push(rec_val);
        raw_signals_store.insert(rec_id, raw_sig);
    }

    // 7. Trends & EventSummary
    let mut trends = Map::new();
    if let Some(dd_tl) = d
        .get("DiagnosticData")
        .and_then(|dd| dd.get("LFPTrendLogs"))
        .and_then(|v| v.as_object())
    {
        for (hemi_key, days_val) in dd_tl {
            let h = hemi_key.rsplit('.').next().unwrap_or(hemi_key).to_string();
            let days_obj = match days_val.as_object() {
                Some(o) => o,
                None => continue,
            };
            let mut pts: Vec<(f64, String, f64, f64)> = Vec::new();
            let mut day_keys: Vec<&String> = days_obj.keys().collect();
            day_keys.sort();
            for dk in day_keys {
                if let Some(arr) = days_obj.get(dk).and_then(|v| v.as_array()) {
                    for pt in arr {
                        let dt = pt.get("DateTime").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        pts.push((
                            parse_iso_seconds(Some(&dt)),
                            dt,
                            clean_float(pt.get("LFP"), 0.0),
                            clean_float(pt.get("AmplitudeInMilliAmps"), 0.0),
                        ));
                    }
                }
            }
            pts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            let n_total = pts.len();
            let pts_sub: Vec<&(f64, String, f64, f64)> = if n_total > 260 {
                linspace_usize(0, n_total - 1, 260)
                    .into_iter()
                    .map(|i| &pts[i])
                    .collect()
            } else {
                pts.iter().collect()
            };
            trends.insert(
                h.clone(),
                json!({
                    "hemisphere": h,
                    "n_days": days_obj.len(),
                    "n_total_points": n_total,
                    "dates": pts_sub.iter().map(|p| p.1.chars().take(10).collect::<String>()).collect::<Vec<_>>(),
                    "timestamps": pts_sub.iter().map(|p| p.1.clone()).collect::<Vec<_>>(),
                    "lfp": pts_sub.iter().map(|p| round_n(p.2, 1)).collect::<Vec<_>>(),
                    "ma": pts_sub.iter().map(|p| round_n(p.3, 2)).collect::<Vec<_>>(),
                }),
            );
        }
    }

    let mut event_summary = Vec::new();
    if let Some(ess) = d
        .get("EventSummary")
        .and_then(|e| e.get("LfpAndAmplitudeSummary"))
        .and_then(|v| v.as_array())
    {
        for es in ess {
            event_summary.push(json!({
                "group": strip_enum(es.get("GroupId")),
                "hemisphere": strip_enum(es.get("Hemisphere")),
                "target": strip_enum(es.get("LeadLocation")).to_uppercase(),
                "above_pct": clean_float(es.get("AboveThresholdPercent"), 0.0),
                "between_pct": clean_float(es.get("BetweenThresholdPercent"), 0.0),
                "below_pct": clean_float(es.get("BelowThresholdPercent"), 0.0),
                "avg_ma": clean_float(es.get("AverageAmplitude"), 0.0),
                "adaptive_pct": clean_float(es.get("TimeAdaptiveRunningPercent"), 0.0),
            }));
        }
    }

    // 8. JSON Inspector Tree
    let mut json_sections = Vec::new();
    if let Some(obj) = d.as_object() {
        for (k, v) in obj {
            match v {
                Value::Object(m) => {
                    let children: Vec<Value> = m
                        .iter()
                        .take(25)
                        .map(|(sk, sv)| {
                            let (preview, tname) = match sv {
                                Value::Object(mm) => (format!("dict ({})", mm.len()), "dict"),
                                Value::Array(aa) => (format!("list ({})", aa.len()), "list"),
                                Value::String(s) => (s.chars().take(64).collect(), "str"),
                                Value::Number(n) => (n.to_string(), "number"),
                                Value::Bool(b) => (b.to_string(), "bool"),
                                Value::Null => ("null".to_string(), "NoneType"),
                            };
                            json!({"path": format!("{k}.{sk}"), "key": sk, "value": preview, "type": tname})
                        })
                        .collect();
                    json_sections.push(json!({
                        "path": k, "key": k, "type": "dict", "count": m.len(), "children": children
                    }));
                }
                Value::Array(arr) => {
                    let children: Vec<Value> = arr
                        .iter()
                        .take(12)
                        .enumerate()
                        .map(|(i, item)| {
                            let (preview, tname) = match item {
                                Value::Object(mm) => (
                                    mm.keys().take(4).cloned().collect::<Vec<_>>().join(", "),
                                    "dict",
                                ),
                                other => (other.to_string().chars().take(64).collect(), "item"),
                            };
                            json!({"path": format!("{k}[{i}]"), "key": format!("[{i}]"), "value": preview, "type": tname})
                        })
                        .collect();
                    json_sections.push(json!({
                        "path": k, "key": k, "type": "list", "count": arr.len(), "children": children
                    }));
                }
                other => {
                    json_sections.push(json!({
                        "path": k, "key": k, "type": "scalar", "count": 1, "value": other.to_string(), "children": []
                    }));
                }
            }
        }
    }

    let mut stim_rates_set = BTreeSet::new();
    for r in &recordings {
        if r.get("source").and_then(|v| v.as_str()) == Some("BrainSenseTimeDomain") {
            if let Some(sr) = r.get("stim_rate_hz").and_then(|v| v.as_f64()) {
                if sr > 0.0 {
                    stim_rates_set.insert((sr * 10.0).round() as i64);
                }
            }
        }
    }
    let mut stim_rates_avail: Vec<f64> = stim_rates_set.into_iter().map(|v| v as f64 / 10.0).collect();
    if stim_rates_avail.is_empty() {
        stim_rates_avail.push(round_n(default_stim_rate, 1));
    }

    let payload = json!({
        "metadata": metadata,
        "config": {
            "beta_band": [BETA_BAND.0, BETA_BAND.1],
            "ftg_half_bw_hz": ftg_half_bw,
            "default_stim_rate_hz": round_n(default_stim_rate, 1),
            "stim_rates_available": stim_rates_avail,
        },
        "leads": leads,
        "groups": groups_out,
        "impedances": impedances,
        "montage": montage_pairs,
        "recordings": recordings,
        "trends": trends,
        "event_summary": event_summary,
        "json_sections": json_sections,
    });

    let mut store = FullStore {
        payload,
        raw_signals: raw_signals_store,
        raw_json: d.clone(),
    };

    // 9-12. Compute Game Theory, Tail Risk, Real Options, and Graph Signal Processing in parallel!
    let gt_hw = (ftg_half_bw * 0.5).clamp(1.0, 2.5);
    let risk_hw = (ftg_half_bw * 0.5).clamp(1.5, 4.0);
    let opt_hw = (ftg_half_bw * 0.5).clamp(1.5, 4.0);
    let gsp_hw = ftg_half_bw.clamp(1.5, 4.0);

    #[cfg(not(target_arch = "wasm32"))]
    let ((gt_val, risk_val), (opt_val, weave_val)) = rayon::join(
        || {
            rayon::join(
                || game::extract_game_theory_bundle(&store, gt_hw, 48),
                || risk::extract_risk_bundle(&store, risk_hw, 64),
            )
        },
        || {
            rayon::join(
                || options::extract_options_bundle(&store, opt_hw),
                || weave::extract_weave_bundle(&store, gsp_hw),
            )
        },
    );
    #[cfg(target_arch = "wasm32")]
    let (gt_val, risk_val, opt_val, weave_val) = (
        game::extract_game_theory_bundle(&store, gt_hw, 48),
        risk::extract_risk_bundle(&store, risk_hw, 64),
        options::extract_options_bundle(&store, opt_hw),
        weave::extract_weave_bundle(&store, gsp_hw),
    );

    if let Some(obj) = store.payload.as_object_mut() {
        obj.insert("game_theory".into(), gt_val);
        obj.insert("risk".into(), risk_val);
        obj.insert("options".into(), opt_val);
        obj.insert("weave".into(), weave_val);
    }

    store
}

pub fn all_contacts_with_data(payload: &Value) -> Vec<String> {
    let mut found: HashSet<String> = HashSet::new();
    if let Some(recs) = payload.get("recordings").and_then(|v| v.as_array()) {
        for r in recs {
            let h = r.get("hemisphere").and_then(|v| v.as_str()).unwrap_or("");
            if h.is_empty() {
                continue;
            }
            for key in ["contacts", "stim_contacts"] {
                if let Some(arr) = r.get(key).and_then(|v| v.as_array()) {
                    for c in arr {
                        if let Some(cs) = c.as_str() {
                            if !cs.is_empty() && cs != "Case" {
                                found.insert(format!("{h}:{cs}"));
                            }
                        }
                    }
                }
            }
        }
    }
    if let Some(mont) = payload.get("montage").and_then(|v| v.as_array()) {
        for m in mont {
            let h = m.get("hemisphere").and_then(|v| v.as_str()).unwrap_or("");
            if h.is_empty() {
                continue;
            }
            if let Some(arr) = m.get("contacts").and_then(|v| v.as_array()) {
                for c in arr {
                    if let Some(cs) = c.as_str() {
                        if !cs.is_empty() && cs != "Case" {
                            found.insert(format!("{h}:{cs}"));
                        }
                    }
                }
            }
        }
    }
    if let Some(imps) = payload.get("impedances").and_then(|v| v.as_object()) {
        for (h, imp) in imps {
            if let Some(mono) = imp.get("monopolar").and_then(|v| v.as_object()) {
                for (c, v) in mono {
                    if !c.is_empty() && c != "Case" && v.as_i64().unwrap_or(0) != 0 {
                        found.insert(format!("{h}:{c}"));
                    }
                }
            }
        }
    }

    let mut ordered = Vec::new();
    for h in ["Left", "Right"] {
        for c in CONTACTS_ORDER {
            let cid = format!("{h}:{c}");
            if found.contains(&cid) {
                ordered.push(cid);
            }
        }
    }
    let mut extras: Vec<String> = found
        .into_iter()
        .filter(|cid| !ordered.contains(cid))
        .collect();
    extras.sort();
    ordered.extend(extras);
    ordered
}
