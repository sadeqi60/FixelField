//! Extreme-Value Theory & Tail-Risk Engine (port of `nr_risk.py` / NeuroRisk).

use crate::dsp::{
    chi2_sf_1df, find_beta_peak, linspace_usize, mean, median, mov_rms, nelder_mead, percentile,
    rbj_bandpass, round_n, round_opt, segment_amplitude_runs, sosfilt, std_dev, AmpSegment,
};
use crate::game::format_g;
use crate::FullStore;
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const FS: f64 = 250.0;
pub const SETTLE: usize = 125;
pub const DEC: usize = 5;
pub const BLOCK: usize = 50;
pub const RUN: usize = 5;
pub const U_Q: f64 = 90.0;
pub const FTG_ENV_N: usize = 25;

fn t_grid() -> Vec<f64> {
    let hi = 600.0f64.log10();
    (0..32)
        .map(|i| round_n(10f64.powf(hi * i as f64 / 31.0), 2))
        .collect()
}

fn decluster(z: &[f64], u: f64, run: usize) -> (Vec<f64>, usize, Vec<usize>) {
    let ex: Vec<usize> = z
        .iter()
        .enumerate()
        .filter(|(_, &v)| v > u)
        .map(|(i, _)| i)
        .collect();
    if ex.is_empty() {
        return (Vec::new(), 0, Vec::new());
    }
    let mut peaks = Vec::new();
    let mut peak_idx = Vec::new();
    let mut start_i = 0usize;
    for i in 1..=ex.len() {
        if i == ex.len() || ex[i] - ex[i - 1] > run {
            let a = ex[start_i];
            let b = ex[i - 1];
            let mut best_k = a;
            let mut best_v = z[a];
            for k in (a + 1)..=b {
                if z[k] > best_v {
                    best_v = z[k];
                    best_k = k;
                }
            }
            peaks.push(best_v);
            peak_idx.push(best_k);
            start_i = i;
        }
    }
    (peaks, ex.len(), peak_idx)
}

fn gpd_pwm(excess: &[f64]) -> (f64, f64) {
    let mut ex: Vec<f64> = excess
        .iter()
        .copied()
        .filter(|&v| v.is_finite() && v > 0.0)
        .collect();
    ex.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let k = ex.len();
    if k < 3 {
        let m = if k > 0 { mean(&ex) } else { 0.1 };
        return (0.0, m.max(1e-4));
    }
    let a0 = mean(&ex);
    let a1: f64 = ex
        .iter()
        .enumerate()
        .map(|(i, &v)| (1.0 - (i as f64 + 1.0 - 0.35) / k as f64) * v)
        .sum::<f64>()
        / k as f64;
    let denom = a0 - 2.0 * a1;
    if denom.abs() < 1e-9 || a0 <= 0.0 {
        return (0.0, a0.max(1e-4));
    }
    let xi = (2.0 - a0 / denom).clamp(-0.55, 0.55);
    let sigma = (2.0 * a0 * a1 / denom).max(1e-4);
    (xi, sigma)
}

fn gpd_fit(excess: &[f64]) -> (f64, f64) {
    let ex: Vec<f64> = excess
        .iter()
        .copied()
        .filter(|&v| v.is_finite() && v > 0.0)
        .collect();
    if ex.len() < 5 {
        return gpd_pwm(&ex);
    }
    let (xi0, sg0) = gpd_pwm(&ex);
    let bounds = [(Some(-0.75), Some(0.75)), (Some(1e-5), Some(100.0))];
    let (p, val) = nelder_mead(
        |params| {
            let xi = params[0];
            let sg = params[1];
            if sg <= 0.0 {
                return 1e12;
            }
            let mut nll = ex.len() as f64 * sg.ln();
            if xi.abs() > 1e-6 {
                let coeff = 1.0 + 1.0 / xi;
                for &y in &ex {
                    let t = 1.0 + xi * y / sg;
                    if t <= 1e-12 {
                        return 1e12;
                    }
                    nll += coeff * t.ln();
                }
            } else {
                for &y in &ex {
                    nll += y / sg;
                }
            }
            if nll.is_finite() { nll } else { 1e12 }
        },
        &[xi0, sg0],
        Some(&bounds),
        300,
    );
    if val < 1e11 && p[0].is_finite() && p[1].is_finite() && p[1] > 0.0 {
        (p[0], p[1])
    } else {
        (xi0, sg0)
    }
}

fn pot_return_level(u: f64, xi: f64, sigma: f64, lam: f64, t_val: f64) -> f64 {
    let m = lam * t_val;
    if m <= 1.0 {
        return f64::NAN;
    }
    if xi.abs() > 1e-6 {
        u + (sigma / xi) * (m.powf(xi) - 1.0)
    } else {
        u + sigma * m.ln()
    }
}

fn block_maxima(seqs_z: &[&[f64]], block: usize) -> Vec<f64> {
    let mut out = Vec::new();
    for z in seqs_z {
        let nb = z.len() / block;
        for i in 0..nb {
            let m = z[i * block..(i + 1) * block]
                .iter()
                .copied()
                .fold(f64::NEG_INFINITY, f64::max);
            out.push(m);
        }
    }
    out
}

fn gev_logpdf_sum(x: &[f64], mu: f64, sg: f64, xi: f64) -> f64 {
    if sg <= 0.0 {
        return -1e12;
    }
    let mut sum = -(x.len() as f64) * sg.ln();
    if xi.abs() > 1e-6 {
        let inv_xi = 1.0 / xi;
        for &xi_val in x {
            let z = (xi_val - mu) / sg;
            let t = 1.0 + xi * z;
            if t <= 1e-12 {
                return -1e12;
            }
            sum -= (1.0 + inv_xi) * t.ln() + t.powf(-inv_xi);
        }
    } else {
        for &xi_val in x {
            let z = (xi_val - mu) / sg;
            sum -= z + (-z.clamp(-40.0, 40.0)).exp();
        }
    }
    sum
}

fn gev_shared_fit(groups: &[&[f64]]) -> (f64, Vec<(f64, f64)>, bool) {
    let k = groups.len();
    if k == 0 {
        return (0.0, Vec::new(), false);
    }
    let mut x0 = Vec::with_capacity(2 * k + 1);
    let mut bounds = Vec::with_capacity(2 * k + 1);
    let mut fallback = Vec::with_capacity(k);
    for g in groups {
        let m = mean(g);
        let s = std_dev(g);
        let mu0 = m - 0.45 * s;
        let sg0 = (s * 0.78).max(1e-3);
        x0.push(mu0);
        x0.push(sg0.ln());
        bounds.push((None, None));
        bounds.push((Some(-8.0), Some(5.0)));
        fallback.push((mu0, sg0));
    }
    x0.push(0.0);
    bounds.push((Some(-0.55), Some(0.55)));

    let (p, best_val) = nelder_mead(
        |params| {
            let xi = params[2 * k];
            let mut tot = 0.0;
            for (i, g) in groups.iter().enumerate() {
                let mu = params[2 * i];
                let sg = params[2 * i + 1].clamp(-8.0, 5.0).exp();
                let v = gev_logpdf_sum(g, mu, sg, xi);
                if v <= -1e11 || !v.is_finite() {
                    return 1e12;
                }
                tot -= v;
            }
            if tot.is_finite() { tot } else { 1e12 }
        },
        &x0,
        Some(&bounds),
        800,
    );

    if best_val < 1e11 {
        let xi = p[2 * k];
        let params: Vec<(f64, f64)> = (0..k)
            .map(|i| (p[2 * i], p[2 * i + 1].clamp(-8.0, 5.0).exp()))
            .collect();
        (xi, params, true)
    } else {
        (0.0, fallback, false)
    }
}

fn gev_return_level(mu: f64, sigma: f64, xi: f64, t_val: f64) -> f64 {
    let t = t_val.max(1.001);
    let y = -(1.0 - 1.0 / t).ln();
    if xi.abs() < 1e-6 {
        mu - sigma * y.ln()
    } else {
        mu + (sigma / xi) * (y.powf(-xi) - 1.0)
    }
}

/// Poisson GLM: `log lambda(a) = r0 + r1 * a` with exposure; returns `(r0, r1, cov_2x2)`.
fn poisson_rate_fit(amps: &[f64], counts: &[f64], exposure: &[f64]) -> (f64, f64, [[f64; 2]; 2]) {
    let tot_c: f64 = counts.iter().sum();
    let tot_e: f64 = exposure.iter().sum::<f64>().max(1e-6);
    let base_rate = (tot_c / tot_e).max(1e-3);

    let uniq: BTreeSet<i64> = amps.iter().map(|&v| (v * 100.0).round() as i64).collect();
    if uniq.len() < 2 || tot_c == 0.0 {
        return (base_rate.ln(), 0.0, [[0.25, 0.0], [0.0, 0.05]]);
    }

    let bounds = [(Some(-10.0), Some(5.0)), (Some(-8.0), Some(5.0))];
    let (p, _) = nelder_mead(
        |params| {
            let r0 = params[0];
            let r1 = params[1];
            let mut nll = 1e-3 * r1 * r1;
            for i in 0..amps.len() {
                let eta = (r0 + r1 * amps[i]).clamp(-15.0, 8.0);
                let lam = eta.exp() * exposure[i].max(1e-6);
                nll += lam - counts[i] * (lam + 1e-300).ln();
            }
            if nll.is_finite() { nll } else { 1e12 }
        },
        &[base_rate.ln(), -0.4],
        Some(&bounds),
        400,
    );

    let r0 = p[0].clamp(-10.0, 5.0);
    let r1 = p[1].clamp(-8.0, 5.0);

    // Fisher information matrix H = X^T diag(lam) X + diag(0, 2e-3)
    let mut h00 = 0.0;
    let mut h01 = 0.0;
    let mut h11 = 2e-3;
    for i in 0..amps.len() {
        let eta = (r0 + r1 * amps[i]).clamp(-15.0, 8.0);
        let lam = eta.exp() * exposure[i].max(1e-6);
        h00 += lam;
        h01 += lam * amps[i];
        h11 += lam * amps[i] * amps[i];
    }
    let det = h00 * h11 - h01 * h01;
    let cov = if det > 1e-9 && det.is_finite() {
        let c00 = (h11 / det).clamp(1e-6, 4.0);
        let c11 = (h00 / det).clamp(1e-6, 4.0);
        let c01 = (-h01 / det).clamp(-(c00 * c11).sqrt() * 0.99, (c00 * c11).sqrt() * 0.99);
        [[c00, c01], [c01, c11]]
    } else {
        [[0.15, 0.0], [0.0, 0.15]]
    };

    (r0, r1, cov)
}

fn evt_var(z: &[f64], p: f64, xi: f64, uq: f64) -> (f64, f64) {
    if z.len() < 20 || xi >= 0.95 {
        return (f64::NAN, f64::NAN);
    }
    let u = percentile(z, uq);
    let ex: Vec<f64> = z.iter().copied().filter(|&v| v > u).map(|v| v - u).collect();
    if ex.len() < 3 {
        return (f64::NAN, f64::NAN);
    }
    let sigma = mean(&ex) * (1.0 - xi);
    if sigma <= 0.0 {
        return (f64::NAN, f64::NAN);
    }
    let zeta = ex.len() as f64 / z.len() as f64;
    let val = if xi.abs() > 1e-6 {
        u + (sigma / xi) * (((1.0 - p) / zeta.max(1e-9)).powf(-xi) - 1.0)
    } else {
        u - sigma * ((1.0 - p) / zeta.max(1e-9)).ln()
    };
    let es = (val + sigma - xi * u) / (1.0 - xi);
    (val, es)
}

fn tail_survival_points(z: &[f64], n_pts: usize) -> Value {
    if z.len() < 10 {
        return json!({"z": [], "p": []});
    }
    let mut s: Vec<f64> = z.iter().copied().filter(|v| v.is_finite()).collect();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = s.len();
    let start = n / 2;
    let rem = n - start;
    let idxs: Vec<usize> = if rem <= n_pts {
        (start..n).collect()
    } else {
        let mut set = BTreeSet::new();
        let n_lin = n_pts / 2;
        for i in 0..n_lin {
            let p = 0.50 + 0.40 * (i as f64 / n_lin.max(1) as f64);
            set.insert(((p * (n - 1) as f64) as usize).clamp(start, n - 1));
        }
        let n_top = n_pts - n_lin;
        let lo = -1.0f64;
        let hi = (1.0 / n as f64).max(1e-4).log10();
        for i in 0..n_top {
            let frac = if n_top > 1 { i as f64 / (n_top - 1) as f64 } else { 0.0 };
            let p = 1.0 - 10f64.powf(lo + (hi - lo) * frac);
            set.insert(((p * (n - 1) as f64) as usize).clamp(start, n - 1));
        }
        set.into_iter().collect()
    };
    let zs: Vec<f64> = idxs.iter().map(|&k| round_n(s[k], 3)).collect();
    let ps: Vec<f64> = idxs
        .iter()
        .map(|&k| round_n((n - k) as f64 / n as f64, 5))
        .collect();
    json!({"z": zs, "p": ps})
}

struct EnvSeq {
    amp: f64,
    t_samples: Vec<usize>,
    beta: Vec<f64>,
    ftg: Vec<f64>,
}

struct SeriesRaw {
    id: String,
    pair: String,
    contacts: Vec<String>,
    stim_hz: f64,
    ftg_center_hz: f64,
    beta_peak_hz: f64,
    beta_band: [f64; 2],
    ftg_band: [f64; 2],
    rec_id: String,
    seqs: Vec<EnvSeq>,
}

fn box_muller(rng: &mut StdRng) -> (f64, f64) {
    let u1: f64 = rng.gen::<f64>().max(1e-12);
    let u2: f64 = rng.gen::<f64>();
    let r = (-2.0 * u1.ln()).sqrt();
    let th = 2.0 * std::f64::consts::PI * u2;
    (r * th.cos(), r * th.sin())
}

fn sample_poisson(rng: &mut StdRng, lambda: f64) -> usize {
    if lambda <= 0.0 {
        return 0;
    }
    if lambda > 30.0 {
        let (z, _) = box_muller(rng);
        return (lambda + lambda.sqrt() * z).round().max(0.0) as usize;
    }
    let l = (-lambda).exp();
    let mut k = 0usize;
    let mut p = 1.0f64;
    loop {
        k += 1;
        p *= rng.gen::<f64>();
        if p <= l {
            return k - 1;
        }
    }
}

pub fn extract_risk_bundle(store: &FullStore, ftg_hw: f64, n_boot: usize) -> Value {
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

    let tg_grid = t_grid();
    let mut rng = StdRng::seed_from_u64(7);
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
        let mut source_recs = stream_recs.clone();
        if !has_amp_sweeps {
            source_recs.extend(montage_recs.iter().copied());
        }

        let mut grouped: BTreeMap<(String, i64), Vec<&Value>> = BTreeMap::new();
        for &r in &source_recs {
            let rid = match r.get("id").and_then(|v| v.as_str()) {
                Some(s) => s,
                None => continue,
            };
            let raw = match store.raw_signals.get(rid) {
                Some(sig) if sig.time_domain_uv.len() >= SETTLE + 50 => sig,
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

        // Pass 1: Causal envelopes
        let mut series_raw: Vec<SeriesRaw> = Vec::new();
        let mut hemi_base_beta: Vec<f64> = Vec::new();
        let mut hemi_base_ftg: Vec<f64> = Vec::new();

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

            let mut base_sig = Vec::new();
            for s in &all_segs {
                if s.amp <= 0.01 && s.n >= 500 {
                    base_sig.extend_from_slice(&x_full[s.start..s.start + s.n]);
                }
            }
            if base_sig.is_empty() {
                base_sig.extend_from_slice(&x_full[..x_full.len().min(2000)]);
            }
            let b_pk = find_beta_peak(&base_sig, FS);
            let b_lo = (b_pk - 3.0).max(8.0);
            let b_hi = (b_pk + 3.0).min(35.0);
            let env_nb = ((1.5 * FS / b_pk.max(8.0)).round() as usize).max(4);

            let ftg_center = shz / 2.0;
            let f_hw = ftg_hw.max(1.5);
            let f_lo = (ftg_center - f_hw).max(35.0);
            let f_hi = (ftg_center + f_hw).min(120.0);

            let sos_b = rbj_bandpass(b_lo, b_hi, FS);
            let sos_f = rbj_bandpass(f_lo, f_hi, FS);

            let mut seqs = Vec::new();
            for s in &all_segs {
                if s.n <= SETTLE + DEC * 4 {
                    continue;
                }
                let xs_slice = &x_full[s.start..s.start + s.n];
                let m = mean(xs_slice);
                let xs: Vec<f64> = xs_slice.iter().map(|&v| v - m).collect();
                let eb = mov_rms(&sosfilt(&sos_b, &xs), env_nb);
                let ef = mov_rms(&sosfilt(&sos_f, &xs), FTG_ENV_N);

                let mut t_samples = Vec::new();
                let mut beta_v = Vec::new();
                let mut ftg_v = Vec::new();
                let mut j = SETTLE;
                while j < s.n {
                    t_samples.push(s.start + j);
                    beta_v.push(eb[j]);
                    ftg_v.push(ef[j]);
                    j += DEC;
                }
                if t_samples.len() < 4 {
                    continue;
                }
                if s.amp <= 0.01 {
                    hemi_base_beta.extend_from_slice(&beta_v);
                    hemi_base_ftg.extend_from_slice(&ftg_v);
                }
                seqs.push(EnvSeq {
                    amp: round_n(s.amp, 2),
                    t_samples,
                    beta: beta_v,
                    ftg: ftg_v,
                });
            }
            if seqs.is_empty() {
                continue;
            }
            let shz_int = shz.round() as i64;
            series_raw.push(SeriesRaw {
                id: format!("{hemi}|{pair}|{shz_int}Hz"),
                pair,
                contacts: contacts_union.into_iter().collect(),
                stim_hz: shz,
                ftg_center_hz: round_n(ftg_center, 2),
                beta_peak_hz: round_n(b_pk, 2),
                beta_band: [round_n(b_lo, 2), round_n(b_hi, 2)],
                ftg_band: [round_n(f_lo, 2), round_n(f_hi, 2)],
                rec_id: rec_id0,
                seqs,
            });
        }

        if series_raw.is_empty() {
            hemis_out.insert(
                hemi.to_string(),
                json!({
                    "hemisphere": hemi,
                    "mode": mode_kind,
                    "amax": 1.0,
                    "stim_rates": [],
                    "series": [],
                    "backtest": [],
                }),
            );
            continue;
        }

        let fallback_beta = if !hemi_base_beta.is_empty() {
            median(&hemi_base_beta)
        } else {
            let all: Vec<f64> = series_raw.iter().flat_map(|sr| sr.seqs.iter().flat_map(|q| q.beta.iter().copied())).collect();
            median(&all)
        };
        let fallback_ftg = if !hemi_base_ftg.is_empty() {
            median(&hemi_base_ftg)
        } else {
            let all: Vec<f64> = series_raw.iter().flat_map(|sr| sr.seqs.iter().flat_map(|q| q.ftg.iter().copied())).collect();
            median(&all)
        };

        // Pass 2: Normalize & fit EVT models
        let mut series_out = Vec::new();
        let mut backtest_all = Vec::new();
        let mut all_amps_hemi: Vec<f64> = Vec::new();
        let mut all_rates_hemi = BTreeSet::new();

        for sr in &series_raw {
            all_rates_hemi.insert((sr.stim_hz * 10.0).round() as i64);
            let mut target_models = serde_json::Map::new();

            for tg in ["beta", "ftg"] {
                let mut zero_raw = Vec::new();
                for q in &sr.seqs {
                    if q.amp <= 0.01 {
                        zero_raw.extend_from_slice(if tg == "beta" { &q.beta } else { &q.ftg });
                    }
                }
                let med_base = if !zero_raw.is_empty() {
                    median(&zero_raw)
                } else if tg == "beta" {
                    fallback_beta
                } else {
                    fallback_ftg
                }
                .max(1e-9);

                let z_seqs: Vec<Vec<f64>> = sr
                    .seqs
                    .iter()
                    .map(|q| {
                        let raw_v = if tg == "beta" { &q.beta } else { &q.ftg };
                        raw_v.iter().map(|&v| v / med_base).collect()
                    })
                    .collect();

                let mut base_all = Vec::new();
                let mut base_indices = Vec::new();
                for (i, q) in sr.seqs.iter().enumerate() {
                    if q.amp <= 0.01 {
                        base_all.extend_from_slice(&z_seqs[i]);
                        base_indices.push(i);
                    }
                }
                if base_all.is_empty() {
                    for (i, zs) in z_seqs.iter().enumerate() {
                        base_all.extend_from_slice(zs);
                        base_indices.push(i);
                    }
                }
                let u = percentile(&base_all, U_Q);

                let mut bpk = Vec::new();
                let mut bnex = 0usize;
                for &i in &base_indices {
                    let (pks, nex, _) = decluster(&z_seqs[i], u, RUN);
                    bpk.extend(pks);
                    bnex += nex;
                }
                let t0 = (base_all.len() as f64 / 50.0).max(0.2);
                let lam0 = bpk.len() as f64 / t0;
                let theta0 = if bnex > 0 { bpk.len() as f64 / bnex as f64 } else { 1.0 };
                let (xi0, sg0) = if bpk.len() >= 3 {
                    let ex: Vec<f64> = bpk.iter().map(|&v| v - u).collect();
                    gpd_fit(&ex)
                } else {
                    (0.0, 0.2)
                };

                let rl0: Vec<f64> = tg_grid
                    .iter()
                    .map(|&tv| pot_return_level(u, xi0, sg0, lam0, tv))
                    .collect();

                // PWM bootstrap 90% CI
                let (rl0_lo, rl0_hi) = if bpk.len() >= 5 {
                    let mut boots: Vec<Vec<f64>> = Vec::with_capacity(n_boot);
                    let mut pk_b = vec![0.0f64; bpk.len()];
                    for _ in 0..n_boot {
                        for j in 0..bpk.len() {
                            pk_b[j] = bpk[rng.gen_range(0..bpk.len())] - u;
                        }
                        let (xi_b, sg_b) = gpd_pwm(&pk_b);
                        let lam_b = sample_poisson(&mut rng, bpk.len() as f64).max(1) as f64 / t0;
                        boots.push(
                            tg_grid
                                .iter()
                                .map(|&tv| pot_return_level(u, xi_b, sg_b, lam_b, tv))
                                .collect(),
                        );
                    }
                    let mut lo = Vec::with_capacity(tg_grid.len());
                    let mut hi = Vec::with_capacity(tg_grid.len());
                    for j in 0..tg_grid.len() {
                        let col: Vec<f64> = boots
                            .iter()
                            .map(|r| r[j])
                            .filter(|v| v.is_finite())
                            .collect();
                        lo.push(percentile(&col, 5.0));
                        hi.push(percentile(&col, 95.0));
                    }
                    (lo, hi)
                } else {
                    (
                        rl0.iter().map(|&v| v * 0.9).collect(),
                        rl0.iter().map(|&v| v * 1.1).collect(),
                    )
                };

                // Per-arm metrics
                let amp_keys: BTreeSet<i64> = sr
                    .seqs
                    .iter()
                    .map(|q| (q.amp * 100.0).round() as i64)
                    .collect();
                let mut arm_rows: Vec<Value> = Vec::new();
                let mut arm_amps_vec: Vec<f64> = Vec::new();
                let mut arm_cnts_vec: Vec<f64> = Vec::new();
                let mut arm_exps_vec: Vec<f64> = Vec::new();
                let mut bm_groups: Vec<Vec<f64>> = Vec::new();

                for ak in amp_keys {
                    let a = ak as f64 / 100.0;
                    all_amps_hemi.push(a);
                    let zs_refs: Vec<&[f64]> = sr
                        .seqs
                        .iter()
                        .enumerate()
                        .filter(|(_, q)| (q.amp * 100.0).round() as i64 == ak)
                        .map(|(i, _)| z_seqs[i].as_slice())
                        .collect();
                    let z: Vec<f64> = zs_refs.iter().flat_map(|s| s.iter().copied()).collect();
                    if z.len() < 5 {
                        continue;
                    }
                    let mut ncl = 0usize;
                    let mut nex = 0usize;
                    for &zz in &zs_refs {
                        let (pks, ex_c, _) = decluster(zz, u, RUN);
                        ncl += pks.len();
                        nex += ex_c;
                    }
                    let bm = block_maxima(&zs_refs, BLOCK);
                    let bm_len = bm.len();
                    bm_groups.push(bm);

                    let v95 = percentile(&z, 95.0);
                    let v99 = percentile(&z, 99.0);
                    let tail95: Vec<f64> = z.iter().copied().filter(|&v| v >= v95).collect();
                    let tail99: Vec<f64> = z.iter().copied().filter(|&v| v >= v99).collect();
                    let cv95 = if tail95.is_empty() { v95 } else { mean(&tail95) };
                    let cv99 = if tail99.is_empty() { v99 } else { mean(&tail99) };
                    let (ev, es) = evt_var(&z, 0.999, xi0, 90.0);
                    let sec = z.len() as f64 / 50.0;
                    let z_max = z.iter().copied().fold(f64::NEG_INFINITY, f64::max);

                    arm_amps_vec.push(a);
                    arm_cnts_vec.push(ncl as f64);
                    arm_exps_vec.push(sec);

                    let amp_str = format_g(a);
                    let shz_int = sr.stim_hz.round() as i64;
                    arm_rows.push(json!({
                        "arm_id": format!("{hemi}|{}|{shz_int}Hz|{amp_str}mA", sr.pair),
                        "hemisphere": hemi,
                        "pair": sr.pair,
                        "contacts": sr.contacts,
                        "stim_hz": sr.stim_hz,
                        "ftg_center_hz": sr.ftg_center_hz,
                        "beta_peak_hz": sr.beta_peak_hz,
                        "rec_id": sr.rec_id,
                        "label": format!("{} · {shz_int}Hz @ {amp_str} mA", sr.pair),
                        "short_label": format!("{}@{amp_str}mA", sr.pair),
                        "amp": round_n(a, 2),
                        "seconds": round_n(sec, 2),
                        "n": z.len(),
                        "mean": round_n(mean(&z), 4),
                        "VaR95": round_n(v95, 4),
                        "VaR99": round_n(v99, 4),
                        "CVaR95": round_n(cv95, 4),
                        "CVaR99": round_n(cv99, 4),
                        "EVT_VaR999": round_opt(ev, 4),
                        "EVT_ES999": round_opt(es, 4),
                        "exceed": nex,
                        "clusters": ncl,
                        "theta": if nex > 0 { round_opt(ncl as f64 / nex as f64, 3) } else { None },
                        "rate": round_n(ncl as f64 / sec.max(0.05), 4),
                        "blocks": bm_len,
                        "max": round_n(z_max, 4),
                        "tail_pts": tail_survival_points(&z, 30),
                    }));
                }

                if arm_rows.is_empty() {
                    continue;
                }

                // Poisson breach-rate model + Cholesky multivariate normal draws
                let (r0, r1, cov) = poisson_rate_fit(&arm_amps_vec, &arm_cnts_vec, &arm_exps_vec);
                let a_hi = arm_amps_vec.iter().copied().fold(0.5f64, f64::max);
                let ag: Vec<f64> = (0..36)
                    .map(|i| round_n(a_hi * i as f64 / 35.0, 3))
                    .collect();
                let l00 = cov[0][0].max(1e-9).sqrt();
                let l10 = cov[1][0] / l00;
                let l11 = (cov[1][1] - l10 * l10).max(1e-9).sqrt();
                let mut draws = Vec::with_capacity(240);
                for _ in 0..240 {
                    let (z0, z1) = box_muller(&mut rng);
                    draws.push((r0 + l00 * z0, r1 + l10 * z0 + l11 * z1));
                }
                let lam_mid: Vec<Option<f64>> = ag
                    .iter()
                    .map(|&a| round_opt((r0 + r1 * a).clamp(-12.0, 6.0).exp(), 4))
                    .collect();
                let mut lam_lo = Vec::with_capacity(ag.len());
                let mut lam_hi = Vec::with_capacity(ag.len());
                for &a in &ag {
                    let vals: Vec<f64> = draws
                        .iter()
                        .map(|&(d0, d1)| (d0 + d1 * a).clamp(-12.0, 6.0).exp())
                        .collect();
                    lam_lo.push(round_opt(percentile(&vals, 5.0), 4));
                    lam_hi.push(round_opt(percentile(&vals, 95.0), 4));
                }

                // Shared-shape GEV
                let ok_idx: Vec<usize> = bm_groups
                    .iter()
                    .enumerate()
                    .filter(|(_, g)| g.len() >= 2)
                    .map(|(i, _)| i)
                    .collect();
                let ok_refs: Vec<&[f64]> = ok_idx.iter().map(|&i| bm_groups[i].as_slice()).collect();
                let (gev_xi, gev_params, gev_ok) = gev_shared_fit(&ok_refs);

                for (i, a_row) in arm_rows.iter_mut().enumerate() {
                    let amp_v = arm_amps_vec[i];
                    let lam_m = (r0 + r1 * amp_v).clamp(-12.0, 6.0).exp();
                    let rl60p = pot_return_level(u, xi0, sg0, lam_m, 60.0);
                    if let Some(obj) = a_row.as_object_mut() {
                        obj.insert("lam_model".to_string(), json!(round_n(lam_m, 5)));
                        obj.insert("gev_mu".to_string(), Value::Null);
                        obj.insert("gev_sigma".to_string(), Value::Null);
                        obj.insert("RL60_gev".to_string(), Value::Null);
                        obj.insert("RL60_pot".to_string(), json!(round_opt(rl60p, 4)));
                    }
                }
                for (j, &i) in ok_idx.iter().enumerate() {
                    let (mu_j, sg_j) = gev_params[j];
                    let rl60g = gev_return_level(mu_j, sg_j, gev_xi, 60.0);
                    if let Some(obj) = arm_rows[i].as_object_mut() {
                        obj.insert("gev_mu".to_string(), json!(round_n(mu_j, 4)));
                        obj.insert("gev_sigma".to_string(), json!(round_n(sg_j, 4)));
                        obj.insert("RL60_gev".to_string(), json!(round_opt(rl60g, 4)));
                    }
                }

                // Compact envelope trace
                let env_trace = build_env_trace(&sr.seqs, &z_seqs, u);

                // Threshold diagnostics (MRL & xi stability across P70..P96)
                let diag = build_diagnostics(&sr.seqs, &z_seqs, &base_all);

                // Kupiec backtest
                let shz_int = sr.stim_hz.round() as i64;
                let series_label = format!("{} · {shz_int}Hz", sr.pair);
                for p_lvl in [0.95f64, 0.99f64] {
                    for meth in ["Empirical", "EVT (POT)"] {
                        let mut x_fail = 0usize;
                        let mut n_tot = 0usize;
                        for zs in &z_seqs {
                            if zs.len() < 120 {
                                continue;
                            }
                            let half = zs.len() / 2;
                            let tr = &zs[..half];
                            let te = &zs[half..];
                            let v = if meth == "Empirical" {
                                percentile(tr, 100.0 * p_lvl)
                            } else {
                                evt_var(tr, p_lvl, xi0, 90.0).0
                            };
                            if !v.is_finite() {
                                continue;
                            }
                            x_fail += te.iter().filter(|&&val| val > v).count();
                            n_tot += te.len();
                        }
                        if n_tot == 0 {
                            continue;
                        }
                        let pi_hat = x_fail as f64 / n_tot as f64;
                        let p_tail = 1.0 - p_lvl;
                        let ll0 = (n_tot - x_fail) as f64 * (1.0 - p_tail).max(1e-12).ln()
                            + x_fail as f64 * p_tail.max(1e-12).ln();
                        let ll1 = (n_tot - x_fail) as f64 * (1.0 - pi_hat).max(1e-12).ln()
                            + x_fail as f64 * pi_hat.max(1e-12).ln();
                        let lr = (-2.0 * (ll0 - ll1)).max(0.0);
                        let kp = chi2_sf_1df(lr);
                        backtest_all.push(json!({
                            "series": series_label,
                            "hemisphere": hemi,
                            "pair": sr.pair,
                            "contacts": sr.contacts,
                            "stim_hz": round_n(sr.stim_hz, 1),
                            "target": tg,
                            "alpha": p_lvl,
                            "method": meth,
                            "test_steps": n_tot,
                            "breaches": x_fail,
                            "expected": round_n(n_tot as f64 * p_tail, 1),
                            "breach_rate": round_n(pi_hat, 4),
                            "kupiec_p": round_opt(kp, 4),
                        }));
                    }
                }

                target_models.insert(
                    tg.to_string(),
                    json!({
                        "u": round_n(u, 4),
                        "med_base": round_n(med_base, 5),
                        "xi0": round_n(xi0, 4),
                        "sigma0": round_n(sg0, 4),
                        "lam0": round_n(lam0, 4),
                        "theta0": round_n(theta0, 4),
                        "n_clusters0": bpk.len(),
                        "gev_xi": round_n(gev_xi, 4),
                        "gev_ok": gev_ok,
                        "rate": [round_n(r0, 4), round_n(r1, 4)],
                        "rl0": rl0.iter().map(|&v| round_opt(v, 4)).collect::<Vec<_>>(),
                        "rl0_lo": rl0_lo.iter().map(|&v| round_opt(v, 4)).collect::<Vec<_>>(),
                        "rl0_hi": rl0_hi.iter().map(|&v| round_opt(v, 4)).collect::<Vec<_>>(),
                        "lam_grid": ag,
                        "lam_mid": lam_mid,
                        "lam_lo": lam_lo,
                        "lam_hi": lam_hi,
                        "arms": arm_rows,
                        "env_trace": env_trace,
                        "diagnostics": diag,
                    }),
                );
            }

            if !target_models.is_empty() {
                let shz_int = sr.stim_hz.round() as i64;
                series_out.push(json!({
                    "id": sr.id,
                    "hemisphere": hemi,
                    "pair": sr.pair,
                    "contacts": sr.contacts,
                    "stim_hz": sr.stim_hz,
                    "ftg_center_hz": sr.ftg_center_hz,
                    "beta_peak_hz": sr.beta_peak_hz,
                    "beta_band": sr.beta_band,
                    "ftg_band": sr.ftg_band,
                    "rec_id": sr.rec_id,
                    "label": format!("{} · {shz_int}Hz", sr.pair),
                    "targets": target_models,
                }));
            }
        }

        let amax = all_amps_hemi.iter().copied().fold(1.0f64, f64::max);
        hemis_out.insert(
            hemi.to_string(),
            json!({
                "hemisphere": hemi,
                "mode": mode_kind,
                "amax": round_n(amax, 2),
                "stim_rates": all_rates_hemi.into_iter().map(|v| v as f64 / 10.0).collect::<Vec<_>>(),
                "series": series_out,
                "backtest": backtest_all,
            }),
        );
    }

    json!({
        "spec": {
            "fs_hz": FS,
            "settle_samples": SETTLE,
            "dec": DEC,
            "block_steps": BLOCK,
            "run_steps": RUN,
            "u_quantile": U_Q,
            "ftg_hw_hz": ftg_hw,
            "T_grid": tg_grid,
        },
        "default_params": {
            "hemisphere": "Left",
            "stim_rate_filter": "ALL",
            "target": "beta",
            "alpha": 0.99,
            "horizon": 60.0,
            "kappa": 0.6,
            "eps": 0.10,
            "metric": "CVaR",
        },
        "hemispheres": hemis_out,
    })
}

fn build_env_trace(seqs: &[EnvSeq], z_seqs: &[Vec<f64>], u: f64) -> Value {
    let mut t_cat = Vec::new();
    let mut z_cat = Vec::new();
    let mut a_cat = Vec::new();
    let mut breaches = Vec::new();

    for (q, z) in seqs.iter().zip(z_seqs.iter()) {
        if z.is_empty() {
            continue;
        }
        for (&ts, &zv) in q.t_samples.iter().zip(z.iter()) {
            t_cat.push(ts as f64 / FS);
            z_cat.push(zv);
            a_cat.push(q.amp);
        }
        let (pks, _, pidx) = decluster(z, u, RUN);
        for (pv, pi) in pks.into_iter().zip(pidx.into_iter()) {
            breaches.push(json!({
                "t": round_n(q.t_samples[pi] as f64 / FS, 2),
                "z": round_n(pv, 3),
                "amp": round_n(q.amp, 2),
            }));
        }
    }

    if t_cat.is_empty() {
        return json!({"t": [], "z": [], "z_max": [], "amp": [], "breaches": []});
    }

    let max_pts = 200usize;
    let n = t_cat.len();
    let (t_out, z_med, z_hi, a_out) = if n > max_pts {
        let edges = linspace_usize(0, n, max_pts + 1);
        let mut to = Vec::with_capacity(max_pts);
        let mut zm = Vec::with_capacity(max_pts);
        let mut zh = Vec::with_capacity(max_pts);
        let mut ao = Vec::with_capacity(max_pts);
        for i in 0..max_pts {
            let i0 = edges[i];
            let i1 = edges[i + 1].max(i0 + 1).min(n);
            to.push(round_n(0.5 * (t_cat[i0] + t_cat[i1 - 1]), 2));
            zm.push(round_n(mean(&z_cat[i0..i1]), 3));
            zh.push(round_n(
                z_cat[i0..i1]
                    .iter()
                    .copied()
                    .fold(f64::NEG_INFINITY, f64::max),
                3,
            ));
            ao.push(round_n(a_cat[i0], 2));
        }
        (to, zm, zh, ao)
    } else {
        let to: Vec<f64> = t_cat.iter().map(|&v| round_n(v, 2)).collect();
        let zm: Vec<f64> = z_cat.iter().map(|&v| round_n(v, 3)).collect();
        let ao: Vec<f64> = a_cat.iter().map(|&v| round_n(v, 2)).collect();
        (to, zm.clone(), zm, ao)
    };

    let breaches_out = if breaches.len() > 100 {
        let idxs = linspace_usize(0, breaches.len() - 1, 100);
        idxs.into_iter().map(|i| breaches[i].clone()).collect()
    } else {
        breaches
    };

    json!({
        "t": t_out,
        "z": z_med,
        "z_max": z_hi,
        "amp": a_out,
        "dur_s": round_n(*t_cat.last().unwrap_or(&0.0), 1),
        "breaches": breaches_out,
    })
}

fn build_diagnostics(seqs: &[EnvSeq], z_seqs: &[Vec<f64>], base: &[f64]) -> Value {
    if base.len() < 60 {
        return json!({"u": [], "mrl": [], "xi": []});
    }
    let mut base_refs: Vec<&[f64]> = seqs
        .iter()
        .enumerate()
        .filter(|(_, q)| q.amp <= 0.01)
        .map(|(i, _)| z_seqs[i].as_slice())
        .collect();
    if base_refs.is_empty() {
        base_refs.push(base);
    }

    let mut u_out = Vec::new();
    let mut mrl_out = Vec::new();
    let mut xi_out = Vec::new();
    let mut q = 70.0;
    while q <= 96.5 {
        let u_val = percentile(base, q);
        u_out.push(round_n(u_val, 3));
        let mut pks = Vec::new();
        for &zz in &base_refs {
            pks.extend(decluster(zz, u_val, RUN).0);
        }
        if pks.len() >= 4 {
            let ex: Vec<f64> = pks.iter().map(|&v| v - u_val).collect();
            mrl_out.push(round_opt(mean(&ex), 3));
            if pks.len() >= 6 {
                let (xi_v, _) = gpd_pwm(&ex);
                xi_out.push(round_opt(xi_v, 3));
            } else {
                xi_out.push(None);
            }
        } else {
            mrl_out.push(None);
            xi_out.push(None);
        }
        q += 2.0;
    }
    json!({"u": u_out, "mrl": mrl_out, "xi": xi_out})
}
