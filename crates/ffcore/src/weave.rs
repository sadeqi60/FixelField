//! Graph Signal Processing Engine (port of `nr_weave.py` / NeuroWeave 5.0).

use crate::dsp::{
    hann_periodic, hilbert, linspace_usize, mean, percentile, rbj_bandpass, rfft_mag2, round_n,
    round_opt, segment_amplitude_runs, sosfiltfilt, AmpSegment,
};
use crate::game::format_g;
use crate::FullStore;
use nalgebra::DMatrix;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const FS: f64 = 250.0;
pub const NPERSEG: usize = 256;
pub const HOP: usize = 128;
pub const SETTLE: usize = 250;
pub const MIN_WIN: usize = 3;
pub const F_LO: f64 = 0.5;
pub const F_HI: f64 = 124.0;
pub const BETA_BAND: (f64, f64) = (13.0, 30.0);
pub const SIGMA_DEFAULT: f64 = 2.0;
pub const SIGMA_GRID: [f64; 13] = [0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 4.5, 5.0, 6.0, 7.0, 8.0];

fn settle_offset(seg_n: usize) -> usize {
    if seg_n >= NPERSEG + SETTLE {
        SETTLE
    } else {
        0
    }
}

fn window_periodograms(xs: &[f64], hann: &[f64], scale: f64) -> Vec<Vec<f64>> {
    if xs.len() < NPERSEG {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut buf = vec![0.0f64; NPERSEG];
    let mut pos = 0usize;
    while pos + NPERSEG <= xs.len() {
        let seg = &xs[pos..pos + NPERSEG];
        let m = mean(seg);
        for i in 0..NPERSEG {
            buf[i] = (seg[i] - m) * hann[i];
        }
        let mut p = rfft_mag2(&buf);
        let nf = p.len();
        for k in 0..nf {
            p[k] *= scale;
            if k >= 1 && k + 1 < nf {
                p[k] *= 2.0;
            }
        }
        out.push(p);
        pos += HOP;
    }
    out
}

fn sqdist(x: &[Vec<f64>]) -> Vec<Vec<f64>> {
    let k = x.len();
    let mut d2 = vec![vec![0.0f64; k]; k];
    for i in 0..k {
        for j in (i + 1)..k {
            let s: f64 = x[i]
                .iter()
                .zip(x[j].iter())
                .map(|(&a, &b)| (a - b) * (a - b))
                .sum();
            d2[i][j] = s;
            d2[j][i] = s;
        }
    }
    d2
}

fn band_mask(lo_hi: (f64, f64), freqs: &[f64]) -> Vec<usize> {
    let mut idxs: Vec<usize> = freqs
        .iter()
        .enumerate()
        .filter(|(_, &f)| f >= lo_hi.0 && f <= lo_hi.1)
        .map(|(i, _)| i)
        .collect();
    if idxs.is_empty() && !freqs.is_empty() {
        let mid = 0.5 * (lo_hi.0 + lo_hi.1);
        let best = freqs
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                (*a - mid)
                    .abs()
                    .partial_cmp(&(*b - mid).abs())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i)
            .unwrap_or(0);
        idxs.push(best);
    }
    idxs
}

fn analyse_graph_measures(
    x: &[Vec<f64>],
    d2: &[Vec<f64>],
    amps: &[f64],
    sigma: f64,
    ftg_band: (f64, f64),
    freqs: &[f64],
) -> Value {
    let k = x.len();
    let nf = freqs.len();
    if k < 2 || nf == 0 {
        return json!({
            "n_nodes": k,
            "fiedler_value": Value::Null,
        });
    }

    let sig = sigma.max(0.1);
    let denom = 2.0 * sig * sig;
    let mut w = vec![vec![0.0f64; k]; k];
    let mut deg = vec![0.0f64; k];
    let mut upper_sum = 0.0f64;
    let mut upper_cnt = 0usize;
    for i in 0..k {
        for j in 0..k {
            if i != j {
                let wij = (-d2[i][j] / denom).exp();
                w[i][j] = wij;
                deg[i] += wij;
                if j > i {
                    upper_sum += wij;
                    upper_cnt += 1;
                }
            }
        }
    }

    let mut l_mat = DMatrix::<f64>::zeros(k, k);
    let mut lsym_mat = DMatrix::<f64>::zeros(k, k);
    let dis: Vec<f64> = deg
        .iter()
        .map(|&d| if d > 0.0 { 1.0 / (d + 1e-12).sqrt() } else { 0.0 })
        .collect();
    for i in 0..k {
        for j in 0..k {
            let lij = if i == j { deg[i] } else { -w[i][j] };
            l_mat[(i, j)] = lij;
            lsym_mat[(i, j)] = dis[i] * lij * dis[j];
        }
    }

    let eig_l = l_mat.symmetric_eigen();
    let mut ord_l: Vec<usize> = (0..k).collect();
    ord_l.sort_by(|&a, &b| {
        eig_l.eigenvalues[a]
            .partial_cmp(&eig_l.eigenvalues[b])
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let lam: Vec<f64> = ord_l
        .iter()
        .map(|&i| eig_l.eigenvalues[i].max(0.0))
        .collect();
    let mut fv: Vec<f64> = (0..k).map(|r| eig_l.eigenvectors[(r, ord_l[1])]).collect();
    if fv[0].abs() > 1e-12 && fv[0] < 0.0 {
        for v in &mut fv {
            *v = -*v;
        }
    }
    let bp = (1..k)
        .find(|&idx| fv[idx] < 0.0)
        .map(|idx| amps[idx])
        .unwrap_or(f64::NAN);

    let eig_ls = lsym_mat.symmetric_eigen();
    let mut ord_ls: Vec<usize> = (0..k).collect();
    ord_ls.sort_by(|&a, &b| {
        eig_ls.eigenvalues[a]
            .partial_cmp(&eig_ls.eigenvalues[b])
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    // GTV(f)
    let mut gtv = vec![0.0f64; nf];
    for i in 0..k {
        for j in 0..k {
            let wij = w[i][j];
            if wij == 0.0 {
                continue;
            }
            for f in 0..nf {
                let d = x[i][f] - x[j][f];
                gtv[f] += wij * d * d;
            }
        }
    }

    // GFT power on centered X using Usym
    let mut col_mean = vec![0.0f64; nf];
    for f in 0..nf {
        col_mean[f] = x.iter().map(|row| row[f]).sum::<f64>() / k as f64;
    }
    let mut p_all = vec![vec![0.0f64; nf]; k];
    for m in 0..k {
        let col_idx = ord_ls[m];
        for f in 0..nf {
            let mut dot = 0.0;
            for i in 0..k {
                dot += eig_ls.eigenvectors[(i, col_idx)] * (x[i][f] - col_mean[f]);
            }
            p_all[m][f] = dot * dot + 1e-12;
        }
    }
    let half = (k / 2).max(1);
    let log_k = (k as f64 + 1e-12).ln();
    let mut lg_f = vec![0.0f64; nf];
    let mut ge_f = vec![0.0f64; nf];
    for f in 0..nf {
        let tot: f64 = (0..k).map(|m| p_all[m][f]).sum();
        let low: f64 = (0..half).map(|m| p_all[m][f]).sum();
        lg_f[f] = low / tot;
        let mut ent = 0.0;
        for m in 0..k {
            let pn = p_all[m][f] / tot;
            ent -= pn * pn.ln();
        }
        ge_f[f] = ent / log_k;
    }

    // Amplitude-step cosine coherence
    let z_rows: Vec<Vec<f64>> = x
        .iter()
        .map(|row| {
            let norm = row.iter().map(|&v| v * v).sum::<f64>().sqrt() + 1e-12;
            row.iter().map(|&v| v / norm).collect()
        })
        .collect();
    let coherence = if k >= 2 {
        (0..(k - 1))
            .map(|i| {
                z_rows[i]
                    .iter()
                    .zip(z_rows[i + 1].iter())
                    .map(|(&a, &b)| a * b)
                    .sum::<f64>()
            })
            .sum::<f64>()
            / (k - 1) as f64
    } else {
        0.0
    };

    let mb = band_mask(BETA_BAND, freqs);
    let mf = band_mask(ftg_band, freqs);

    let mean_idx = |arr: &[f64], idxs: &[usize]| -> f64 {
        idxs.iter().map(|&i| arr[i]).sum::<f64>() / idxs.len().max(1) as f64
    };
    let ib = *mb
        .iter()
        .max_by(|&&a, &&b| gtv[a].partial_cmp(&gtv[b]).unwrap_or(std::cmp::Ordering::Equal))
        .unwrap_or(&0);
    let jf = *mf
        .iter()
        .max_by(|&&a, &&b| gtv[a].partial_cmp(&gtv[b]).unwrap_or(std::cmp::Ordering::Equal))
        .unwrap_or(&0);
    let ipk = (0..nf)
        .max_by(|&a, &b| gtv[a].partial_cmp(&gtv[b]).unwrap_or(std::cmp::Ordering::Equal))
        .unwrap_or(0);

    let lam_max = lam[k - 1];
    let gap_ratio = if lam_max > 1e-12 {
        lam[1] / lam_max
    } else {
        f64::NAN
    };
    let mean_w = if upper_cnt > 0 {
        upper_sum / upper_cnt as f64
    } else {
        0.0
    };

    json!({
        "n_nodes": k,
        "fiedler_value": round_opt(lam[1], 5),
        "gtv_beta": round_opt(mean_idx(&gtv, &mb), 5),
        "gtv_ftg": round_opt(mean_idx(&gtv, &mf), 5),
        "gtv_total": round_opt(mean(&gtv), 5),
        "lgfe_beta": round_opt(mean_idx(&lg_f, &mb), 5),
        "lgfe_ftg": round_opt(mean_idx(&lg_f, &mf), 5),
        "lgfe_all": round_opt(mean(&lg_f), 5),
        "gse_beta": round_opt(mean_idx(&ge_f, &mb), 5),
        "gse_ftg": round_opt(mean_idx(&ge_f, &mf), 5),
        "gse_all": round_opt(mean(&ge_f), 5),
        "coherence": round_opt(coherence, 5),
        "lambda_max": round_opt(lam_max, 5),
        "spectral_gap_ratio": round_opt(gap_ratio, 5),
        "mean_w": round_opt(mean_w, 5),
        "fiedler_breakpoint": round_opt(bp, 5),
        "gtv_peak_freq": round_opt(freqs[ipk], 5),
        "gtv_beta_peak_freq": round_opt(freqs[ib], 5),
        "gtv_beta_peak_power": round_opt(gtv[ib], 5),
        "gtv_ftg_peak_freq": round_opt(freqs[jf], 5),
        "gtv_ftg_peak_power": round_opt(gtv[jf], 5),
    })
}

fn compute_phase_bundle(
    x_full: &[f64],
    segs: &[AmpSegment],
    amps: &[f64],
    ftg_band: (f64, f64),
) -> Value {
    let n_tot = x_full.len();
    if n_tot < 64 || segs.is_empty() {
        return json!({});
    }
    let best_seg = segs
        .iter()
        .max_by(|a, b| {
            (a.amp > 0.0)
                .cmp(&(b.amp > 0.0))
                .then_with(|| a.amp.partial_cmp(&b.amp).unwrap_or(std::cmp::Ordering::Equal))
                .then_with(|| a.n.cmp(&b.n))
        })
        .unwrap();

    let mut s0 = best_seg.start + settle_offset(best_seg.n);
    let mut s1 = (best_seg.start + best_seg.n).min(s0 + (1.2 * FS) as usize);
    if s1 <= s0 + 64 {
        s0 = 0;
        s1 = n_tot.min(300);
    }

    let mut phase_map = serde_json::Map::new();
    for (bname, band, tau_samp) in [("beta", BETA_BAND, 3usize), ("ftg", ftg_band, 1usize)] {
        let sos = rbj_bandpass(band.0, band.1, FS);
        let xf = sosfiltfilt(&sos, x_full);
        let z = hilbert(&xf);

        let mut clock_rows = Vec::new();
        for &a_val in amps {
            let mut sum_cos = 0.0;
            let mut sum_sin = 0.0;
            let mut sum_env = 0.0;
            let mut cnt = 0usize;
            for s in segs {
                if (s.amp - a_val).abs() < 1e-4 {
                    let a0 = s.start + settle_offset(s.n);
                    let a1 = (s.start + s.n).min(n_tot);
                    for i in a0..a1 {
                        let ang = z[i].im.atan2(z[i].re);
                        sum_cos += ang.cos();
                        sum_sin += ang.sin();
                        sum_env += z[i].norm();
                        cnt += 1;
                    }
                }
            }
            let (r_val, mu_ang, mu_env) = if cnt >= 32 {
                let mc = sum_cos / cnt as f64;
                let ms = sum_sin / cnt as f64;
                (mc.hypot(ms), ms.atan2(mc), sum_env / cnt as f64)
            } else {
                (0.0, 0.0, 0.0)
            };
            clock_rows.push(json!({
                "label": format_g(a_val),
                "amp": round_n(a_val, 3),
                "R": round_n(r_val, 4),
                "angle": round_n(mu_ang, 4),
                "env": round_n(mu_env, 3),
            }));
        }

        let seg_len = s1.saturating_sub(s0);
        let mags: Vec<f64> = z[s0..s1].iter().map(|c| c.norm()).collect();
        let scale_p = {
            let p95 = percentile(&mags, 95.0);
            if p95.is_finite() && p95 > 1e-9 { p95 } else { 1.0 }
        };
        let idx_sub = linspace_usize(0, seg_len.saturating_sub(1), seg_len.min(180));
        let loop_x: Vec<f64> = idx_sub
            .iter()
            .map(|&i| round_n(z[s0 + i].re / scale_p, 3))
            .collect();
        let loop_y: Vec<f64> = idx_sub
            .iter()
            .map(|&i| round_n(z[s0 + i].im / scale_p, 3))
            .collect();

        let x_d = &xf[s0..s1];
        let abs_xd: Vec<f64> = x_d.iter().map(|v| v.abs()).collect();
        let scale_d = {
            let p95 = percentile(&abs_xd, 95.0);
            if p95.is_finite() && p95 > 1e-9 { p95 } else { 1.0 }
        };
        let n_d = x_d.len().saturating_sub(tau_samp).max(1);
        let idx_d = linspace_usize(0, n_d.saturating_sub(1), n_d.min(180));
        let delay_x: Vec<f64> = idx_d
            .iter()
            .map(|&i| round_n(x_d[i] / scale_d, 3))
            .collect();
        let delay_y: Vec<f64> = idx_d
            .iter()
            .map(|&i| {
                let j = (i + tau_samp).min(x_d.len().saturating_sub(1));
                round_n(x_d[j] / scale_d, 3)
            })
            .collect();

        phase_map.insert(
            bname.to_string(),
            json!({
                "band": [round_n(band.0, 2), round_n(band.1, 2)],
                "seg_label": format!("{} mA", format_g(best_seg.amp)),
                "tau_ms": round_n(1000.0 * tau_samp as f64 / FS, 1),
                "clock": clock_rows,
                "loop_x": loop_x,
                "loop_y": loop_y,
                "delay_x": delay_x,
                "delay_y": delay_y,
            }),
        );
    }

    Value::Object(phase_map)
}

fn compute_montage_phase_bundle(
    pair_signals: &[(String, Vec<f64>)],
    ftg_band: (f64, f64),
) -> Value {
    if pair_signals.is_empty() {
        return json!({});
    }
    let (rep_label, rep_x) = pair_signals
        .iter()
        .max_by_key(|(_, x)| x.len())
        .unwrap();
    let s1 = rep_x.len().min((1.2 * FS) as usize);

    let mut phase_map = serde_json::Map::new();
    for (bname, band, tau_samp) in [("beta", BETA_BAND, 3usize), ("ftg", ftg_band, 1usize)] {
        let sos = rbj_bandpass(band.0, band.1, FS);
        let mut clock_rows = Vec::new();
        for (idx, (lbl, x)) in pair_signals.iter().enumerate() {
            if x.len() < 64 {
                clock_rows.push(json!({"label": lbl, "amp": idx as f64, "R": 0.0, "angle": 0.0, "env": 0.0}));
                continue;
            }
            let xf = sosfiltfilt(&sos, x);
            let z = hilbert(&xf);
            let mut sc = 0.0;
            let mut ss = 0.0;
            let mut se = 0.0;
            for c in &z {
                let ang = c.im.atan2(c.re);
                sc += ang.cos();
                ss += ang.sin();
                se += c.norm();
            }
            let n = z.len() as f64;
            let mc = sc / n;
            let ms = ss / n;
            clock_rows.push(json!({
                "label": lbl,
                "amp": idx as f64,
                "R": round_n(mc.hypot(ms), 4),
                "angle": round_n(ms.atan2(mc), 4),
                "env": round_n(se / n, 3),
            }));
        }

        let xf = sosfiltfilt(&sos, rep_x);
        let z = hilbert(&xf);
        let mags: Vec<f64> = z[..s1].iter().map(|c| c.norm()).collect();
        let scale_p = {
            let p95 = percentile(&mags, 95.0);
            if p95.is_finite() && p95 > 1e-9 { p95 } else { 1.0 }
        };
        let idx_sub = linspace_usize(0, s1.saturating_sub(1), s1.min(180));
        let x_d = &xf[..s1];
        let abs_xd: Vec<f64> = x_d.iter().map(|v| v.abs()).collect();
        let scale_d = {
            let p95 = percentile(&abs_xd, 95.0);
            if p95.is_finite() && p95 > 1e-9 { p95 } else { 1.0 }
        };
        let n_d = x_d.len().saturating_sub(tau_samp).max(1);
        let idx_d = linspace_usize(0, n_d.saturating_sub(1), n_d.min(180));

        phase_map.insert(
            bname.to_string(),
            json!({
                "band": [round_n(band.0, 2), round_n(band.1, 2)],
                "seg_label": format!("Pair {rep_label}"),
                "tau_ms": round_n(1000.0 * tau_samp as f64 / FS, 1),
                "clock": clock_rows,
                "loop_x": idx_sub.iter().map(|&i| round_n(z[i].re / scale_p, 3)).collect::<Vec<_>>(),
                "loop_y": idx_sub.iter().map(|&i| round_n(z[i].im / scale_p, 3)).collect::<Vec<_>>(),
                "delay_x": idx_d.iter().map(|&i| round_n(x_d[i] / scale_d, 3)).collect::<Vec<_>>(),
                "delay_y": idx_d.iter().map(|&i| round_n(x_d[(i + tau_samp).min(x_d.len().saturating_sub(1))] / scale_d, 3)).collect::<Vec<_>>(),
            }),
        );
    }

    Value::Object(phase_map)
}

pub fn extract_weave_bundle(store: &FullStore, ftg_hw: f64) -> Value {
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

    let hann = hann_periodic(NPERSEG);
    let scale = 1.0 / (FS * hann.iter().map(|w| w * w).sum::<f64>());
    let freqs_all: Vec<f64> = (0..=NPERSEG / 2)
        .map(|k| k as f64 * FS / NPERSEG as f64)
        .collect();
    let fmask: Vec<usize> = freqs_all
        .iter()
        .enumerate()
        .filter(|(_, &f)| (F_LO..=F_HI).contains(&f))
        .map(|(i, _)| i)
        .collect();
    let freqs: Vec<f64> = fmask.iter().map(|&i| freqs_all[i]).collect();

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

        let mut series_out = Vec::new();
        let mut stim_rates_hemi = BTreeSet::new();
        let mode_kind: &str;

        if has_amp_sweeps {
            mode_kind = "amplitude_sweep";
            let mut grouped: BTreeMap<(String, i64), Vec<&Value>> = BTreeMap::new();
            for &r in &stream_recs {
                let rid = match r.get("id").and_then(|v| v.as_str()) {
                    Some(s) => s,
                    None => continue,
                };
                let raw = match store.raw_signals.get(rid) {
                    Some(sig) if sig.time_domain_uv.len() >= NPERSEG => sig,
                    _ => continue,
                };
                let fs = if raw.fs_hz > 0.0 { raw.fs_hz } else { FS };
                if (fs - FS).abs() > 1.0 {
                    continue;
                }
                let shz = round_n(
                    r.get("stim_rate_hz")
                        .and_then(|v| v.as_f64())
                        .filter(|&v| v > 0.0)
                        .unwrap_or(default_stim),
                    1,
                );
                let pair = r.get("pair").and_then(|v| v.as_str()).unwrap_or("").to_string();
                grouped
                    .entry((pair, (shz * 10.0).round() as i64))
                    .or_default()
                    .push(r);
            }

            for ((pair, shz_k), rec_list) in grouped {
                let shz = shz_k as f64 / 10.0;
                let mut all_segs = Vec::new();
                let mut x_full = Vec::new();
                let mut contacts_union = BTreeSet::new();
                let rec_id0 = rec_list[0]
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();

                for r in &rec_list {
                    let rid = r.get("id").and_then(|v| v.as_str()).unwrap_or("");
                    let raw = &store.raw_signals[rid];
                    let offset = x_full.len();
                    let segs = segment_amplitude_runs(raw.time_domain_uv.len(), FS, &raw.amp_t, &raw.amp_ma);
                    for s in segs {
                        all_segs.push(AmpSegment {
                            start: offset + s.start,
                            n: s.n,
                            amp: s.amp,
                        });
                    }
                    x_full.extend_from_slice(&raw.time_domain_uv);
                    for key in ["contacts", "stim_contacts"] {
                        if let Some(arr) = r.get(key).and_then(|v| v.as_array()) {
                            for c in arr {
                                if let Some(cs) = c.as_str() {
                                    if !cs.is_empty() && cs != "Case" {
                                        contacts_union.insert(cs.to_string());
                                    }
                                }
                            }
                        }
                    }
                }
                if x_full.is_empty() {
                    continue;
                }

                let mut acc: BTreeMap<i64, (Vec<f64>, usize)> = BTreeMap::new();
                for s in &all_segs {
                    let a = s.start + settle_offset(s.n);
                    let b = (s.start + s.n).min(x_full.len());
                    if b <= a || b - a < NPERSEG {
                        continue;
                    }
                    let pw = window_periodograms(&x_full[a..b], &hann, scale);
                    if pw.is_empty() {
                        continue;
                    }
                    let ak = (s.amp * 1000.0).round() as i64;
                    let entry = acc.entry(ak).or_insert_with(|| (vec![0.0; NPERSEG / 2 + 1], 0));
                    for row in &pw {
                        for (k, &v) in row.iter().enumerate() {
                            entry.0[k] += v;
                        }
                    }
                    entry.1 += pw.len();
                }

                let mut amp_keys: Vec<i64> = acc
                    .iter()
                    .filter(|(_, (_, nw))| *nw >= MIN_WIN)
                    .map(|(&ak, _)| ak)
                    .collect();
                if amp_keys.len() < 2 {
                    amp_keys = acc
                        .iter()
                        .filter(|(_, (_, nw))| *nw >= 1)
                        .map(|(&ak, _)| ak)
                        .collect();
                }
                if amp_keys.len() < 2 {
                    continue;
                }

                let amps: Vec<f64> = amp_keys.iter().map(|&ak| ak as f64 / 1000.0).collect();
                let nwin: Vec<usize> = amp_keys.iter().map(|&ak| acc[&ak].1).collect();
                let x_mat: Vec<Vec<f64>> = amp_keys
                    .iter()
                    .map(|&ak| {
                        let (sum_p, nw) = &acc[&ak];
                        let inv = 1.0 / *nw as f64;
                        fmask
                            .iter()
                            .map(|&fi| (sum_p[fi] * inv).max(1e-12).log10())
                            .collect()
                    })
                    .collect();
                let d2 = sqdist(&x_mat);
                let node_labels: Vec<String> = amps.iter().map(|&a| format_g(a)).collect();

                let ftg_center = shz / 2.0;
                let ftg_b = ((ftg_center - ftg_hw).max(35.0), (ftg_center + ftg_hw).min(122.0));
                let phase = compute_phase_bundle(&x_full, &all_segs, &amps, ftg_b);
                let default_measures =
                    analyse_graph_measures(&x_mat, &d2, &amps, SIGMA_DEFAULT, ftg_b, &freqs);

                stim_rates_hemi.insert(shz_k);
                let shz_int = shz.round() as i64;
                series_out.push(json!({
                    "id": format!("{hemi}|{pair}|{shz_int}Hz"),
                    "label": format!("{pair} · {shz_int} Hz ({} amps)", amps.len()),
                    "kind": "amplitude_sweep",
                    "hemisphere": hemi,
                    "pair": pair,
                    "contacts": contacts_union.into_iter().collect::<Vec<_>>(),
                    "stim_hz": shz,
                    "ftg_center_hz": round_n(ftg_center, 2),
                    "rec_id": rec_id0,
                    "duration_s": round_n(x_full.len() as f64 / FS, 1),
                    "amps": amps.iter().map(|&a| round_n(a, 3)).collect::<Vec<_>>(),
                    "node_labels": node_labels,
                    "nwin": nwin,
                    "X": x_mat.iter().map(|row| row.iter().map(|&v| round_n(v, 3)).collect::<Vec<_>>()).collect::<Vec<_>>(),
                    "d2": d2.iter().map(|row| row.iter().map(|&v| round_n(v, 3)).collect::<Vec<_>>()).collect::<Vec<_>>(),
                    "phase": phase,
                    "default_measures": default_measures,
                }));
            }
        } else {
            mode_kind = "montage_survey_graph";
            let mut pair_rows: Vec<(String, Vec<f64>, usize, String)> = Vec::new();
            let mut pair_sigs: Vec<(String, Vec<f64>)> = Vec::new();
            let mut contacts_union_all = BTreeSet::new();
            let mut shz = default_stim;

            for &r in &montage_recs {
                let rid = match r.get("id").and_then(|v| v.as_str()) {
                    Some(s) => s,
                    None => continue,
                };
                let raw = match store.raw_signals.get(rid) {
                    Some(sig) if sig.time_domain_uv.len() >= NPERSEG => sig,
                    _ => continue,
                };
                let pw = window_periodograms(&raw.time_domain_uv, &hann, scale);
                if pw.is_empty() {
                    continue;
                }
                shz = round_n(
                    r.get("stim_rate_hz")
                        .and_then(|v| v.as_f64())
                        .filter(|&v| v > 0.0)
                        .unwrap_or(default_stim),
                    1,
                );
                let inv = 1.0 / pw.len() as f64;
                let mean_p: Vec<f64> = fmask
                    .iter()
                    .map(|&fi| (pw.iter().map(|row| row[fi]).sum::<f64>() * inv).max(1e-12).log10())
                    .collect();
                let pair = r.get("pair").and_then(|v| v.as_str()).unwrap_or("").to_string();
                pair_rows.push((pair.clone(), mean_p, pw.len(), rid.to_string()));
                pair_sigs.push((pair, raw.time_domain_uv.clone()));
                if let Some(arr) = r.get("contacts").and_then(|v| v.as_array()) {
                    for c in arr {
                        if let Some(cs) = c.as_str() {
                            if !cs.is_empty() && cs != "Case" {
                                contacts_union_all.insert(cs.to_string());
                            }
                        }
                    }
                }
            }

            if pair_rows.len() >= 2 {
                let x_mat: Vec<Vec<f64>> = pair_rows.iter().map(|pr| pr.1.clone()).collect();
                let d2 = sqdist(&x_mat);
                let amps: Vec<f64> = (0..pair_rows.len()).map(|i| i as f64).collect();
                let node_labels: Vec<String> = pair_rows.iter().map(|pr| pr.0.clone()).collect();
                let nwin: Vec<usize> = pair_rows.iter().map(|pr| pr.2).collect();
                let ftg_center = shz / 2.0;
                let ftg_b = ((ftg_center - ftg_hw).max(35.0), (ftg_center + ftg_hw).min(122.0));
                let phase = compute_montage_phase_bundle(&pair_sigs, ftg_b);
                let default_measures =
                    analyse_graph_measures(&x_mat, &d2, &amps, SIGMA_DEFAULT, ftg_b, &freqs);
                let total_dur: f64 = pair_sigs.iter().map(|(_, x)| x.len() as f64 / FS).sum();
                let shz_int = shz.round() as i64;
                stim_rates_hemi.insert((shz * 10.0).round() as i64);

                series_out.push(json!({
                    "id": format!("{hemi}|Survey|{shz_int}Hz"),
                    "label": format!("{hemi} Montage Graph ({} pairs)", pair_rows.len()),
                    "kind": "montage_survey",
                    "hemisphere": hemi,
                    "pair": "Survey",
                    "contacts": contacts_union_all.into_iter().collect::<Vec<_>>(),
                    "stim_hz": shz,
                    "ftg_center_hz": round_n(ftg_center, 2),
                    "rec_id": pair_rows[0].3,
                    "duration_s": round_n(total_dur, 1),
                    "amps": amps,
                    "node_labels": node_labels,
                    "nwin": nwin,
                    "X": x_mat.iter().map(|row| row.iter().map(|&v| round_n(v, 3)).collect::<Vec<_>>()).collect::<Vec<_>>(),
                    "d2": d2.iter().map(|row| row.iter().map(|&v| round_n(v, 3)).collect::<Vec<_>>()).collect::<Vec<_>>(),
                    "phase": phase,
                    "default_measures": default_measures,
                }));
            }
        }

        hemis_out.insert(
            hemi.to_string(),
            json!({
                "hemisphere": hemi,
                "mode": mode_kind,
                "stim_rates": stim_rates_hemi.into_iter().map(|v| v as f64 / 10.0).collect::<Vec<_>>(),
                "series": series_out,
            }),
        );
    }

    json!({
        "spec": {
            "fs_hz": FS,
            "nperseg": NPERSEG,
            "hop": HOP,
            "settle_samples": SETTLE,
            "beta_band": [BETA_BAND.0, BETA_BAND.1],
            "ftg_hw_hz": ftg_hw,
            "sigma_default": SIGMA_DEFAULT,
            "sigma_grid": SIGMA_GRID,
        },
        "freqs": freqs.iter().map(|&f| round_n(f, 2)).collect::<Vec<_>>(),
        "default_params": {
            "hemisphere": "Left",
            "stim_rate_filter": "ALL",
            "sigma": SIGMA_DEFAULT,
            "series_id": "",
            "phase_band": "ftg",
            "node_size_metric": "local_ftg",
        },
        "hemispheres": hemis_out,
    })
}
