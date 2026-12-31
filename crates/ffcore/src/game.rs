//! Game-Theory Engine (port of `nr_game.py`).
//! Extracts window-level beta suppression & FTG dB biomarkers, arms, and
//! Stackelberg follower dose-response fits with bootstrap bands.

use crate::dsp::{
    find_beta_peak, hann_symmetric, mean, median, nelder_mead, percentile, polyfit, polyval,
    rfft_mag2, round_n, segment_amplitude_runs, std_dev,
};
use crate::FullStore;
use nalgebra::{DMatrix, DVector};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub const FS: f64 = 250.0;
pub const WIN: usize = 500;
pub const HOP: usize = 250;
pub const SETTLE: usize = 125;

fn sig_eval(a: f64, smax: f64, a50: f64, k: f64) -> f64 {
    let z = ((a - a50) / k.max(1e-3)).clamp(-40.0, 40.0);
    smax / (1.0 + (-z).exp())
}

fn fit_beta_curve(a: &[f64], y: &[f64], grid: &[f64]) -> Vec<f64> {
    let uniq: BTreeSet<i64> = a.iter().map(|&v| (v * 100.0).round() as i64).collect();
    if uniq.len() < 3 {
        let deg = if uniq.len() >= 2 { 1 } else { 0 };
        let coef = polyfit(a, y, deg, None);
        return grid.iter().map(|&q| polyval(&coef, q)).collect();
    }
    let ymax = y
        .iter()
        .copied()
        .fold(1.0f64, f64::max)
        .max(1.0);
    let amax = a.iter().copied().fold(0.5f64, f64::max);
    let amed = median(a) + 0.1;
    let bounds = [
        (Some(0.0), Some(25.0)),
        (Some(0.0), Some((amax * 2.0).max(10.0))),
        (Some(0.05), Some(5.0)),
    ];
    let (p, _sse) = nelder_mead(
        |params| {
            let (smax, a50, k) = (params[0], params[1], params[2]);
            a.iter()
                .zip(y.iter())
                .map(|(&ai, &yi)| {
                    let r = sig_eval(ai, smax, a50, k) - yi;
                    r * r
                })
                .sum::<f64>()
        },
        &[ymax, amed, 0.5],
        Some(&bounds),
        400,
    );
    grid.iter().map(|&q| sig_eval(q, p[0], p[1], p[2])).collect()
}

fn fit_ftg_curve(a: &[f64], y: &[f64], grid: &[f64]) -> Vec<f64> {
    let uniq: BTreeSet<i64> = a.iter().map(|&v| (v * 100.0).round() as i64).collect();
    let amax = a.iter().copied().fold(0.0f64, f64::max);
    if uniq.len() < 2 || amax <= 0.0 {
        let m = mean(y);
        return vec![m; grid.len()];
    }
    let n = a.len();
    let bv = DVector::from_column_slice(y);
    let mut best_sse = f64::INFINITY;
    let mut best_params = (mean(y), 0.0f64, 0.0f64);

    for step in 0..=20 {
        let aon = amax * (step as f64) / 20.0;
        let mut xmat = DMatrix::<f64>::zeros(n, 2);
        for i in 0..n {
            xmat[(i, 0)] = 1.0;
            xmat[(i, 1)] = (a[i] - aon).max(0.0);
        }
        let svd = xmat.svd(true, true);
        if let Ok(sol) = svd.solve(&bv, 1e-12) {
            let f0 = sol[0];
            let g = sol[1].max(0.0);
            let sse: f64 = (0..n)
                .map(|i| {
                    let pred = f0 + g * (a[i] - aon).max(0.0);
                    (pred - y[i]).powi(2)
                })
                .sum();
            if sse < best_sse {
                best_sse = sse;
                best_params = (f0, g, aon);
            }
        }
    }
    let (f0, g, aon) = best_params;
    grid.iter()
        .map(|&q| f0 + g * (q - aon).max(0.0))
        .collect()
}

struct WinRow {
    rec_id: String,
    pair: String,
    stim_hz: f64,
    amp: f64,
    beta_db: f64,
    ftg_db: f64,
    base_beta_db: Option<f64>,
}

pub fn extract_game_theory_bundle(store: &FullStore, ftg_hw: f64, n_boot: usize) -> Value {
    let payload = &store.payload;
    let recordings = payload
        .get("recordings")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let default_stim = payload
        .get("config")
        .and_then(|c| c.get("default_stim_rate_hz"))
        .and_then(|v| v.as_f64())
        .unwrap_or(145.0);

    let hann = hann_symmetric(WIN);
    let s2: f64 = hann.iter().map(|w| w * w).sum();
    let freqs: Vec<f64> = (0..=WIN / 2).map(|k| k as f64 * FS / WIN as f64).collect();
    let mut rng = StdRng::seed_from_u64(42);

    let mut hemis_out = serde_json::Map::new();

    for hemi in ["Left", "Right"] {
        let stream_recs: Vec<&Value> = recordings
            .iter()
            .filter(|r| {
                r.get("source").and_then(|s| s.as_str()) == Some("BrainSenseTimeDomain")
                    && r.get("hemisphere").and_then(|s| s.as_str()) == Some(hemi)
            })
            .collect();
        let montage_recs: Vec<&Value> = recordings
            .iter()
            .filter(|r| {
                r.get("source").and_then(|s| s.as_str()) == Some("LfpMontageTimeDomain")
                    && r.get("hemisphere").and_then(|s| s.as_str()) == Some(hemi)
            })
            .collect();

        let mut distinct_amps = BTreeSet::new();
        for r in &stream_recs {
            if let Some(steps) = r.get("amp_steps").and_then(|v| v.as_array()) {
                for st in steps {
                    if let Some(a) = st.get("amp_ma").and_then(|v| v.as_f64()) {
                        distinct_amps.insert((a * 10.0).round() as i64);
                    }
                }
            }
        }
        let has_amp_sweeps = distinct_amps.len() >= 2;
        let mode_kind = if has_amp_sweeps {
            "amplitude_sweep"
        } else {
            "contact_survey_and_stream"
        };
        let mut source_recs: Vec<&Value> = stream_recs.clone();
        if !has_amp_sweeps {
            source_recs.extend(montage_recs.iter().copied());
        }

        let mut rec_meta_by_id: HashMap<String, &Value> = HashMap::new();
        let mut window_rows: Vec<WinRow> = Vec::new();
        let mut series_meta: Vec<Value> = Vec::new();
        let mut series_peak_map: HashMap<(String, i64), f64> = HashMap::new();

        for &r in &source_recs {
            let rec_id = match r.get("id").and_then(|v| v.as_str()) {
                Some(s) => s.to_string(),
                None => continue,
            };
            rec_meta_by_id.insert(rec_id.clone(), r);
            let raw = match store.raw_signals.get(&rec_id) {
                Some(sig) if sig.time_domain_uv.len() >= WIN => sig,
                _ => continue,
            };
            let fs = if raw.fs_hz > 0.0 { raw.fs_hz } else { FS };
            if (fs - FS).abs() > 1.0 {
                continue;
            }
            let x = &raw.time_domain_uv;
            let segs = segment_amplitude_runs(x.len(), fs, &raw.amp_t, &raw.amp_ma);

            let mut base_sig = Vec::new();
            for s in &segs {
                if s.amp <= 0.01 && s.n >= WIN {
                    base_sig.extend_from_slice(&x[s.start..s.start + s.n]);
                }
            }
            if base_sig.is_empty() {
                let take_n = x.len().min(WIN * 6);
                base_sig.extend_from_slice(&x[..take_n]);
            }
            let b_peak = find_beta_peak(&base_sig, fs);
            let b_lo = (b_peak - 3.0).max(8.0);
            let b_hi = (b_peak + 3.0).min(35.0);

            let stim_hz = r
                .get("stim_rate_hz")
                .and_then(|v| v.as_f64())
                .filter(|&v| v > 0.0)
                .unwrap_or(default_stim);
            let ftg_tgt = stim_hz / 2.0;
            let hw = ftg_hw.max(1.0);

            let bb_idx: Vec<usize> = freqs
                .iter()
                .enumerate()
                .filter(|(_, &f)| f >= b_lo && f <= b_hi)
                .map(|(i, _)| i)
                .collect();
            let fb_idx: Vec<usize> = freqs
                .iter()
                .enumerate()
                .filter(|(_, &f)| (f - ftg_tgt).abs() <= hw)
                .map(|(i, _)| i)
                .collect();
            let nb_idx: Vec<usize> = freqs
                .iter()
                .enumerate()
                .filter(|(_, &f)| {
                    (f >= ftg_tgt - 6.0 && f <= ftg_tgt - 2.5)
                        || (f >= ftg_tgt + 2.5 && f <= ftg_tgt + 6.0)
                })
                .map(|(i, _)| i)
                .collect();

            let pair = r
                .get("pair")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let shz_r = round_n(stim_hz, 1);

            let mut rec_wins = Vec::new();
            let mut windowed = vec![0.0f64; WIN];
            for s in &segs {
                let start_off = if s.n >= WIN + SETTLE { SETTLE } else { 0 };
                let mut pos = start_off;
                while pos + WIN <= s.n {
                    let chunk = &x[s.start + pos..s.start + pos + WIN];
                    let m = mean(chunk);
                    for i in 0..WIN {
                        windowed[i] = (chunk[i] - m) * hann[i];
                    }
                    let mag2 = rfft_mag2(&windowed);
                    let denom = fs * s2;
                    let b_mean = if bb_idx.is_empty() {
                        1e-12
                    } else {
                        bb_idx.iter().map(|&k| mag2[k] / denom).sum::<f64>() / bb_idx.len() as f64
                    };
                    let b_db = 10.0 * b_mean.max(1e-12).log10();

                    let f_num = if fb_idx.is_empty() {
                        1e-12
                    } else {
                        (fb_idx.iter().map(|&k| mag2[k] / denom).sum::<f64>() / fb_idx.len() as f64)
                            .max(1e-12)
                    };
                    let f_den = if nb_idx.is_empty() {
                        1e-12
                    } else {
                        let nb_vals: Vec<f64> = nb_idx.iter().map(|&k| mag2[k] / denom).collect();
                        median(&nb_vals).max(1e-12)
                    };
                    let f_db = 10.0 * (f_num / f_den).log10();

                    rec_wins.push(WinRow {
                        rec_id: rec_id.clone(),
                        pair: pair.clone(),
                        stim_hz: shz_r,
                        amp: round_n(s.amp, 2),
                        beta_db: b_db,
                        ftg_db: f_db,
                        base_beta_db: None,
                    });
                    pos += HOP;
                }
            }

            if rec_wins.is_empty() {
                continue;
            }
            let zero_vals: Vec<f64> = rec_wins
                .iter()
                .filter(|w| w.amp <= 0.01)
                .map(|w| w.beta_db)
                .collect();
            let base_beta_db = if zero_vals.is_empty() {
                None
            } else {
                Some(mean(&zero_vals))
            };
            for w in &mut rec_wins {
                w.base_beta_db = base_beta_db;
            }
            let n_rec_wins = rec_wins.len();
            window_rows.extend(rec_wins);

            series_peak_map.insert((pair.clone(), (shz_r * 10.0).round() as i64), round_n(b_peak, 2));
            series_meta.push(json!({
                "rec_id": rec_id,
                "pair": pair,
                "stim_hz": shz_r,
                "ftg_center_hz": round_n(ftg_tgt, 2),
                "beta_peak_hz": round_n(b_peak, 2),
                "beta_band": [round_n(b_lo, 2), round_n(b_hi, 2)],
                "n_windows": n_rec_wins,
            }));
        }

        if window_rows.is_empty() {
            hemis_out.insert(
                hemi.to_string(),
                json!({
                    "hemisphere": hemi,
                    "mode": mode_kind,
                    "amax": 1.0,
                    "stim_rates": [],
                    "arms": [],
                    "stackelberg_fits": [],
                    "series_meta": [],
                }),
            );
            continue;
        }

        let all_beta_db: Vec<f64> = window_rows.iter().map(|w| w.beta_db).collect();
        let hemi_med_beta = median(&all_beta_db);

        let amax = window_rows
            .iter()
            .map(|w| w.amp)
            .fold(0.5f64, f64::max);
        let stim_rates: Vec<f64> = {
            let mut set = BTreeSet::new();
            for w in &window_rows {
                set.insert((w.stim_hz * 10.0).round() as i64);
            }
            set.into_iter().map(|v| v as f64 / 10.0).collect()
        };

        // Group into Arms: (pair, stim_hz_key, amp_key)
        let mut arm_groups: BTreeMap<(String, i64, i64), Vec<(f64, f64, &str)>> = BTreeMap::new();
        let mut series_groups: BTreeMap<(String, i64), Vec<(f64, f64, f64, &str)>> = BTreeMap::new();

        for w in &window_rows {
            let base_b = w.base_beta_db.unwrap_or(hemi_med_beta);
            let beta_supp = base_b - w.beta_db;
            let shz_k = (w.stim_hz * 10.0).round() as i64;
            let amp_k = (w.amp * 100.0).round() as i64;
            arm_groups
                .entry((w.pair.clone(), shz_k, amp_k))
                .or_default()
                .push((beta_supp, w.ftg_db, &w.rec_id));
            series_groups
                .entry((w.pair.clone(), shz_k))
                .or_default()
                .push((w.amp, beta_supp, w.ftg_db, &w.rec_id));
        }

        let mut arms_list = Vec::new();
        for ((pair, shz_k, amp_k), grp) in &arm_groups {
            let shz = *shz_k as f64 / 10.0;
            let amp_val = *amp_k as f64 / 100.0;
            let rid0 = grp[0].2;
            let mut contacts = BTreeSet::new();
            if let Some(rm) = rec_meta_by_id.get(rid0) {
                for key in ["contacts", "stim_contacts"] {
                    if let Some(arr) = rm.get(key).and_then(|v| v.as_array()) {
                        for c in arr {
                            if let Some(cs) = c.as_str() {
                                if !cs.is_empty() && cs != "Case" {
                                    contacts.insert(cs.to_string());
                                }
                            }
                        }
                    }
                }
            }
            let bs_arr: Vec<f64> = grp.iter().map(|x| round_n(x.0, 3)).collect();
            let ft_arr: Vec<f64> = grp.iter().map(|x| round_n(x.1, 3)).collect();
            let b_peak = series_peak_map
                .get(&(pair.clone(), *shz_k))
                .copied()
                .unwrap_or(20.0);
            let amp_str = format_g(amp_val);
            let shz_int = shz.round() as i64;
            arms_list.push(json!({
                "arm_id": format!("{hemi}|{pair}|{shz_int}Hz|{amp_str}mA"),
                "hemisphere": hemi,
                "pair": pair,
                "contacts": contacts.into_iter().collect::<Vec<_>>(),
                "stim_hz": shz,
                "ftg_center_hz": round_n(shz / 2.0, 2),
                "beta_peak_hz": b_peak,
                "amp": round_n(amp_val, 2),
                "energy": round_n((amp_val / amax).powi(2), 4),
                "n": grp.len(),
                "rec_id": rid0,
                "label": format!("{pair} · {shz_int}Hz @ {amp_str} mA"),
                "short_label": format!("{pair}@{amp_str}mA"),
                "beta_supp_mean": round_n(mean(&bs_arr), 3),
                "beta_supp_sd": round_n(std_dev(&bs_arr), 3),
                "ftg_db_mean": round_n(mean(&ft_arr), 3),
                "ftg_db_sd": round_n(std_dev(&ft_arr), 3),
                "win_beta_supp": bs_arr,
                "win_ftg_db": ft_arr,
            }));
        }

        // Stackelberg follower fits with bootstrap bands
        let mut stack_fits = Vec::new();
        for ((pair, shz_k), grp) in &series_groups {
            let a_vals: Vec<f64> = grp.iter().map(|x| x.0).collect();
            let uniq_a: BTreeSet<i64> = a_vals.iter().map(|&v| (v * 100.0).round() as i64).collect();
            if uniq_a.len() < 2 {
                continue;
            }
            let yb: Vec<f64> = grp.iter().map(|x| x.1).collect();
            let yf: Vec<f64> = grp.iter().map(|x| x.2).collect();
            let rid0 = grp[0].3;
            let mut fit_contacts = BTreeSet::new();
            if let Some(rm) = rec_meta_by_id.get(rid0) {
                for key in ["contacts", "stim_contacts"] {
                    if let Some(arr) = rm.get(key).and_then(|v| v.as_array()) {
                        for c in arr {
                            if let Some(cs) = c.as_str() {
                                if !cs.is_empty() && cs != "Case" {
                                    fit_contacts.insert(cs.to_string());
                                }
                            }
                        }
                    }
                }
            }
            let a_hi = a_vals.iter().copied().fold(0.0f64, f64::max);
            let mut grid = Vec::new();
            let mut g_val = 0.0;
            while g_val <= a_hi + 1e-9 {
                grid.push(round_n(g_val, 2));
                g_val += 0.05;
            }
            if grid.len() < 2 {
                grid = (0..=10)
                    .map(|i| round_n(a_hi.max(0.5) * i as f64 / 10.0, 2))
                    .collect();
            }

            let mid_b = fit_beta_curve(&a_vals, &yb, &grid);
            let mid_f = fit_ftg_curve(&a_vals, &yf, &grid);

            let n_pts = a_vals.len();
            let mut boots_b: Vec<Vec<f64>> = Vec::with_capacity(n_boot);
            let mut boots_f: Vec<Vec<f64>> = Vec::with_capacity(n_boot);
            let mut ba = vec![0.0f64; n_pts];
            let mut byb = vec![0.0f64; n_pts];
            let mut byf = vec![0.0f64; n_pts];

            for _ in 0..n_boot {
                let mut bu = BTreeSet::new();
                for i in 0..n_pts {
                    let ix = rng.gen_range(0..n_pts);
                    ba[i] = a_vals[ix];
                    byb[i] = yb[ix];
                    byf[i] = yf[ix];
                    bu.insert((ba[i] * 100.0).round() as i64);
                }
                if bu.len() < 2 {
                    continue;
                }
                boots_b.push(fit_beta_curve(&ba, &byb, &grid));
                boots_f.push(fit_ftg_curve(&ba, &byf, &grid));
            }

            let (b_lo, b_hi, f_lo, f_hi) = if !boots_b.is_empty() {
                let m = grid.len();
                let mut blo = Vec::with_capacity(m);
                let mut bhi = Vec::with_capacity(m);
                let mut flo = Vec::with_capacity(m);
                let mut fhi = Vec::with_capacity(m);
                for j in 0..m {
                    let col_b: Vec<f64> = boots_b.iter().map(|r| r[j]).collect();
                    let col_f: Vec<f64> = boots_f.iter().map(|r| r[j]).collect();
                    blo.push(percentile(&col_b, 10.0));
                    bhi.push(percentile(&col_b, 90.0));
                    flo.push(percentile(&col_f, 10.0));
                    fhi.push(percentile(&col_f, 90.0));
                }
                (blo, bhi, flo, fhi)
            } else {
                (
                    mid_b.iter().map(|&v| v - 0.5).collect(),
                    mid_b.iter().map(|&v| v + 0.5).collect(),
                    mid_f.iter().map(|&v| v - 0.5).collect(),
                    mid_f.iter().map(|&v| v + 0.5).collect(),
                )
            };

            let shz = *shz_k as f64 / 10.0;
            let shz_int = shz.round() as i64;
            let b_peak = series_peak_map
                .get(&(pair.clone(), *shz_k))
                .copied()
                .unwrap_or(20.0);

            stack_fits.push(json!({
                "id": format!("{hemi}|{pair}|{shz_int}Hz"),
                "hemisphere": hemi,
                "pair": pair,
                "contacts": fit_contacts.into_iter().collect::<Vec<_>>(),
                "stim_hz": shz,
                "ftg_center_hz": round_n(shz / 2.0, 2),
                "beta_peak_hz": b_peak,
                "amax_series": round_n(a_hi, 2),
                "grid": grid,
                "beta": mid_b.iter().map(|&v| round_n(v, 3)).collect::<Vec<_>>(),
                "beta_lo": b_lo.iter().map(|&v| round_n(v, 3)).collect::<Vec<_>>(),
                "beta_hi": b_hi.iter().map(|&v| round_n(v, 3)).collect::<Vec<_>>(),
                "ftg": mid_f.iter().map(|&v| round_n(v, 3)).collect::<Vec<_>>(),
                "ftg_lo": f_lo.iter().map(|&v| round_n(v, 3)).collect::<Vec<_>>(),
                "ftg_hi": f_hi.iter().map(|&v| round_n(v, 3)).collect::<Vec<_>>(),
            }));
        }

        hemis_out.insert(
            hemi.to_string(),
            json!({
                "hemisphere": hemi,
                "mode": mode_kind,
                "amax": round_n(amax, 2),
                "stim_rates": stim_rates,
                "n_windows_total": window_rows.len(),
                "arms": arms_list,
                "stackelberg_fits": stack_fits,
                "series_meta": series_meta,
            }),
        );
    }

    json!({
        "window_spec": {
            "fs_hz": FS,
            "win_samples": WIN,
            "hop_samples": HOP,
            "settle_samples": SETTLE,
            "ftg_hw_hz": ftg_hw,
        },
        "scenarios": {
            "Efficacy-first": {"wb": 1.0, "wf": 0.2, "we": 0.2},
            "Dyskinesia-averse": {"wb": 1.0, "wf": 1.5, "we": 0.2},
            "Battery-saver": {"wb": 1.0, "wf": 0.4, "we": 1.5},
            "Balanced": {"wb": 1.0, "wf": 0.7, "we": 0.6},
        },
        "default_weights": {
            "wb": 1.0,
            "wf": 0.6,
            "we": 0.5,
            "tau": 2.0,
            "ftg_safe": 4.0,
        },
        "hemispheres": hemis_out,
    })
}

pub fn format_g(v: f64) -> String {
    let r = round_n(v, 2);
    if (r - r.round()).abs() < 1e-9 {
        format!("{}", r.round() as i64)
    } else {
        let s = format!("{:.2}", r);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}
