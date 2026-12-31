//! Real Options & Log-OU Engine (port of `nr_options.py` / NeuroOptions).

use crate::dsp::{
    brentq, find_beta_peak, mean, median, mov_rms, norm_cdf, percentile, polyfit, rbj_bandpass,
    round_n, round_opt, segment_amplitude_runs, sosfilt, std_dev, variance, AmpSegment,
};
use crate::game::format_g;
use crate::FullStore;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const FS: f64 = 250.0;
pub const SETTLE: usize = 125;
pub const DEC: usize = 5;
pub const DT: f64 = 0.02;
pub const FTG_ENV_N: usize = 25;

#[derive(Clone, Debug)]
struct OuParams {
    theta: f64,
    kappa: f64,
    sigma: f64,
    s: f64,
    n: usize,
    halflife_ms: f64,
}

fn ou_fit(seqs: &[&[f64]]) -> OuParams {
    let logs: Vec<Vec<f64>> = seqs
        .iter()
        .filter(|s| s.len() > 5)
        .map(|s| s.iter().map(|&v| v.max(1e-4).ln()).collect())
        .collect();
    if logs.is_empty() {
        let flat: Vec<f64> = seqs
            .iter()
            .flat_map(|s| s.iter().map(|&v| v.max(1e-4).ln()))
            .collect();
        let th = mean(&flat);
        let s = if flat.len() > 1 {
            std_dev(&flat).max(0.05)
        } else {
            0.25
        };
        let kap = 6.0;
        return OuParams {
            theta: th,
            kappa: kap,
            sigma: s * (2.0 * kap).sqrt(),
            s,
            n: flat.len(),
            halflife_ms: 1000.0 * 2.0f64.ln() / kap,
        };
    }

    let mut x_all = Vec::new();
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    for l in &logs {
        x_all.extend_from_slice(l);
        xs.extend_from_slice(&l[..l.len() - 1]);
        ys.extend_from_slice(&l[1..]);
    }
    let mx = mean(&xs);
    let my = mean(&ys);
    let mut num = 0.0;
    let mut den = 0.0;
    for i in 0..xs.len() {
        let dx = xs[i] - mx;
        num += dx * (ys[i] - my);
        den += dx * dx;
    }
    let phi = (num / den.max(1e-12)).clamp(1e-3, 0.999);
    let kap = -phi.ln() / DT;
    let th = mean(&x_all);
    let s2 = variance(&x_all).max(1e-4);
    OuParams {
        theta: th,
        kappa: kap,
        sigma: (s2 * 2.0 * kap).sqrt(),
        s: s2.sqrt(),
        n: x_all.len(),
        halflife_ms: 1000.0 * 2.0f64.ln() / kap,
    }
}

fn ou_moments(x0: f64, p: &OuParams, t_val: f64) -> (f64, f64) {
    let e = (-p.kappa * t_val).exp();
    (p.theta + (x0 - p.theta) * e, p.s * p.s * (1.0 - e * e))
}

fn black76(f_val: f64, k_val: f64, v: f64, is_call: bool) -> f64 {
    if k_val <= 0.0 {
        return if is_call { f_val.max(0.0) } else { 0.0 };
    }
    let v = v.max(1e-12);
    let sv = v.sqrt();
    let d1 = ((f_val.max(1e-12) / k_val).ln() + 0.5 * v) / sv;
    let d2 = d1 - sv;
    if is_call {
        f_val * norm_cdf(d1) - k_val * norm_cdf(d2)
    } else {
        k_val * norm_cdf(-d2) - f_val * norm_cdf(-d1)
    }
}

fn price_from_logn(m: f64, v: f64, legs: &[(f64, bool, f64)]) -> f64 {
    let f_val = (m + 0.5 * v.max(0.0)).exp();
    legs.iter()
        .filter(|&&(_, _, k)| k > 0.0)
        .map(|&(sg, is_call, k)| sg * black76(f_val, k, v, is_call))
        .sum()
}

fn strategy_legs(name: &str, k_burst: f64, k_low: f64, k_set: f64, wing: f64, k_ftg: f64) -> Vec<(f64, bool, f64)> {
    let kc = k_burst + 0.6;
    let w = wing.max(0.05);
    match name {
        "call" | "calendar" => vec![(1.0, true, k_burst)],
        "strangle" => vec![(1.0, false, k_low), (1.0, true, k_burst)],
        "straddle" => vec![(1.0, false, k_set), (1.0, true, k_set)],
        "butterfly" => vec![
            (1.0 / w, true, (k_set - w).max(0.05)),
            (-2.0 / w, true, k_set),
            (1.0 / w, true, k_set + w),
        ],
        "bullspread" => vec![(1.0, true, k_burst), (-1.0, true, kc)],
        "ftgcall" => vec![(1.0, true, k_ftg)],
        _ => vec![(1.0, true, k_burst)],
    }
}

fn payoff_mean(s_arr: &[f64], legs: &[(f64, bool, f64)]) -> f64 {
    if s_arr.is_empty() {
        return 0.0;
    }
    let sum: f64 = s_arr
        .iter()
        .map(|&s| {
            legs.iter()
                .map(|&(sg, is_call, k)| {
                    sg * if is_call { (s - k).max(0.0) } else { (k - s).max(0.0) }
                })
                .sum::<f64>()
        })
        .sum();
    sum / s_arr.len() as f64
}

fn binomial_ou(x0: f64, p: &OuParams, t_val: f64, k_val: f64, steps: usize) -> (f64, f64) {
    let steps = steps.max(4);
    let dt = t_val.max(1e-3) / steps as f64;
    let sig = p.sigma.max(1e-4);
    let dx = sig * dt.sqrt();

    let mut v_am: Vec<f64> = (0..=steps)
        .map(|i| {
            let x = x0 + dx * (2.0 * i as f64 - steps as f64);
            (x.clamp(-15.0, 15.0).exp() - k_val).max(0.0)
        })
        .collect();
    let mut v_eu = v_am.clone();
    let c_pu = p.kappa * dt.sqrt() / (2.0 * sig);

    for n in (0..steps).rev() {
        let mut next_am = Vec::with_capacity(n + 1);
        let mut next_eu = Vec::with_capacity(n + 1);
        for i in 0..=n {
            let x = x0 + dx * (2.0 * i as f64 - n as f64);
            let pu = (0.5 + c_pu * (p.theta - x)).clamp(0.0, 1.0);
            let cont_am = pu * v_am[i + 1] + (1.0 - pu) * v_am[i];
            let cont_eu = pu * v_eu[i + 1] + (1.0 - pu) * v_eu[i];
            let ex = (x.clamp(-15.0, 15.0).exp() - k_val).max(0.0);
            next_am.push(cont_am.max(ex));
            next_eu.push(cont_eu);
        }
        v_am = next_am;
        v_eu = next_eu;
    }
    (v_am[0], v_eu[0])
}

fn implied_vol(price: f64, f_val: f64, k_val: f64) -> f64 {
    let intrinsic = (f_val - k_val).max(0.0);
    if !(price > intrinsic + 1e-7 && price < f_val - 1e-7) {
        return f64::NAN;
    }
    brentq(|s| black76(f_val, k_val, s * s, true) - price, 1e-4, 5.0, 1e-9, 80).unwrap_or(f64::NAN)
}

fn compact_hist(s: &[f64], xmax: f64, n_bins: usize) -> Vec<f64> {
    if s.is_empty() {
        return vec![0.0; n_bins];
    }
    let mut counts = vec![0usize; n_bins];
    let inv_w = n_bins as f64 / xmax;
    for &v in s {
        if v >= 0.0 && v <= xmax {
            let mut idx = (v * inv_w).floor() as usize;
            if idx >= n_bins {
                idx = n_bins - 1;
            }
            counts[idx] += 1;
        }
    }
    let mx = counts.iter().copied().max().unwrap_or(0);
    if mx == 0 {
        return vec![0.0; n_bins];
    }
    counts
        .into_iter()
        .map(|c| round_n(c as f64 / mx as f64, 3))
        .collect()
}

struct OptSeq {
    amp: f64,
    beta: Vec<f64>,
    ftg: Vec<f64>,
}

struct OptSeriesRaw {
    id: String,
    pair: String,
    contacts: Vec<String>,
    stim_hz: f64,
    ftg_center_hz: f64,
    beta_peak_hz: f64,
    rec_id: String,
    seqs: Vec<OptSeq>,
}

pub fn extract_options_bundle(store: &FullStore, ftg_hw: f64) -> Value {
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

    let smile_ks: Vec<f64> = (0..=17).map(|i| round_n(0.5 + 0.1 * i as f64, 2)).collect();
    let chain_ks: Vec<f64> = (0..12).map(|i| round_n(0.4 + 0.15 * i as f64, 2)).collect();
    let strats = ["call", "strangle", "straddle", "butterfly", "bullspread"];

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

        let mut series_raw: Vec<OptSeriesRaw> = Vec::new();
        let mut hemi_base_beta = Vec::new();
        let mut hemi_base_ftg = Vec::new();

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
                if s.n <= SETTLE + DEC * 6 {
                    continue;
                }
                let xs_slice = &x_full[s.start..s.start + s.n];
                let m = mean(xs_slice);
                let xs: Vec<f64> = xs_slice.iter().map(|&v| v - m).collect();
                let eb = mov_rms(&sosfilt(&sos_b, &xs), env_nb);
                let ef = mov_rms(&sosfilt(&sos_f, &xs), FTG_ENV_N);

                let mut beta_v = Vec::new();
                let mut ftg_v = Vec::new();
                let mut j = SETTLE;
                while j < s.n {
                    beta_v.push(eb[j]);
                    ftg_v.push(ef[j]);
                    j += DEC;
                }
                if beta_v.len() < 6 {
                    continue;
                }
                if s.amp <= 0.01 {
                    hemi_base_beta.extend_from_slice(&beta_v);
                    hemi_base_ftg.extend_from_slice(&ftg_v);
                }
                seqs.push(OptSeq {
                    amp: round_n(s.amp, 2),
                    beta: beta_v,
                    ftg: ftg_v,
                });
            }
            if seqs.is_empty() {
                continue;
            }
            let shz_int = shz.round() as i64;
            series_raw.push(OptSeriesRaw {
                id: format!("{hemi}|{pair}|{shz_int}Hz"),
                pair,
                contacts: contacts_union.into_iter().collect(),
                stim_hz: shz,
                ftg_center_hz: round_n(ftg_center, 2),
                beta_peak_hz: round_n(b_pk, 2),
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
                }),
            );
            continue;
        }

        let fb_beta = if !hemi_base_beta.is_empty() {
            median(&hemi_base_beta)
        } else {
            let all: Vec<f64> = series_raw.iter().flat_map(|sr| sr.seqs.iter().flat_map(|q| q.beta.iter().copied())).collect();
            median(&all)
        };
        let fb_ftg = if !hemi_base_ftg.is_empty() {
            median(&hemi_base_ftg)
        } else {
            let all: Vec<f64> = series_raw.iter().flat_map(|sr| sr.seqs.iter().flat_map(|q| q.ftg.iter().copied())).collect();
            median(&all)
        };

        let mut series_out = Vec::new();
        let mut all_amps_hemi = Vec::new();
        let mut all_rates_hemi = BTreeSet::new();

        for sr in &series_raw {
            all_rates_hemi.insert((sr.stim_hz * 10.0).round() as i64);

            let zero_b: Vec<f64> = sr.seqs.iter().filter(|q| q.amp <= 0.01).flat_map(|q| q.beta.iter().copied()).collect();
            let zero_f: Vec<f64> = sr.seqs.iter().filter(|q| q.amp <= 0.01).flat_map(|q| q.ftg.iter().copied()).collect();
            let med_b = (if !zero_b.is_empty() { median(&zero_b) } else { fb_beta }).max(1e-9);
            let med_f = (if !zero_f.is_empty() { median(&zero_f) } else { fb_ftg }).max(1e-9);

            let sb_seqs: Vec<Vec<f64>> = sr.seqs.iter().map(|q| q.beta.iter().map(|&v| v / med_b).collect()).collect();
            let sf_seqs: Vec<Vec<f64>> = sr.seqs.iter().map(|q| q.ftg.iter().map(|&v| v / med_f).collect()).collect();

            let mut base_b = Vec::new();
            let mut base_f = Vec::new();
            for (i, q) in sr.seqs.iter().enumerate() {
                if q.amp <= 0.01 {
                    base_b.extend_from_slice(&sb_seqs[i]);
                    base_f.extend_from_slice(&sf_seqs[i]);
                }
            }
            if base_b.is_empty() {
                for s in &sb_seqs { base_b.extend_from_slice(s); }
                for s in &sf_seqs { base_f.extend_from_slice(s); }
            }

            let k_burst = round_n(percentile(&base_b, 75.0), 4);
            let k_low = 0.5;
            let k_set = 0.7;
            let wing = 0.25;
            let k_ftg = round_n(percentile(&base_f, 90.0), 4);

            let amp_keys: BTreeSet<i64> = sr.seqs.iter().map(|q| (q.amp * 100.0).round() as i64).collect();
            let mut arm_rows = Vec::new();
            let mut smiles = serde_json::Map::new();

            let mut fit_amps = Vec::new();
            let mut fit_w = Vec::new();
            let mut fit_bth = Vec::new();
            let mut fit_bs = Vec::new();
            let mut fit_fth = Vec::new();
            let mut fit_fs = Vec::new();

            for ak in amp_keys {
                let a = ak as f64 / 100.0;
                all_amps_hemi.push(a);
                let sb_refs: Vec<&[f64]> = sr
                    .seqs
                    .iter()
                    .enumerate()
                    .filter(|(_, q)| (q.amp * 100.0).round() as i64 == ak)
                    .map(|(i, _)| sb_seqs[i].as_slice())
                    .collect();
                let sf_refs: Vec<&[f64]> = sr
                    .seqs
                    .iter()
                    .enumerate()
                    .filter(|(_, q)| (q.amp * 100.0).round() as i64 == ak)
                    .map(|(i, _)| sf_seqs[i].as_slice())
                    .collect();
                let sb_flat: Vec<f64> = sb_refs.iter().flat_map(|s| s.iter().copied()).collect();
                let sf_flat: Vec<f64> = sf_refs.iter().flat_map(|s| s.iter().copied()).collect();
                if sb_flat.len() < 6 {
                    continue;
                }
                let pb = ou_fit(&sb_refs);
                let pf = ou_fit(&sf_refs);

                fit_amps.push(a);
                fit_w.push((pb.n as f64).max(1.0).sqrt());
                fit_bth.push(pb.theta);
                fit_bs.push(pb.s);
                fit_fth.push(pf.theta);
                fit_fs.push(pf.s);

                let amp_str = format_g(a);
                let shz_int = sr.stim_hz.round() as i64;
                let mut row = serde_json::Map::new();
                row.insert("arm_id".into(), json!(format!("{hemi}|{}|{shz_int}Hz|{amp_str}mA", sr.pair)));
                row.insert("hemisphere".into(), json!(hemi));
                row.insert("pair".into(), json!(sr.pair));
                row.insert("contacts".into(), json!(sr.contacts));
                row.insert("stim_hz".into(), json!(sr.stim_hz));
                row.insert("ftg_center_hz".into(), json!(sr.ftg_center_hz));
                row.insert("beta_peak_hz".into(), json!(sr.beta_peak_hz));
                row.insert("rec_id".into(), json!(sr.rec_id));
                row.insert("label".into(), json!(format!("{} · {shz_int}Hz @ {amp_str} mA", sr.pair)));
                row.insert("short_label".into(), json!(format!("{}@{amp_str}mA", sr.pair)));
                row.insert("amp".into(), json!(round_n(a, 2)));
                row.insert("seconds".into(), json!(round_n(sb_flat.len() as f64 * DT, 2)));
                row.insert("b_theta".into(), json!(round_n(pb.theta, 4)));
                row.insert("b_kappa".into(), json!(round_n(pb.kappa, 3)));
                row.insert("b_sigma".into(), json!(round_n(pb.sigma, 4)));
                row.insert("b_s".into(), json!(round_n(pb.s, 4)));
                row.insert("b_n".into(), json!(pb.n));
                row.insert("b_halflife_ms".into(), json!(round_n(pb.halflife_ms, 1)));
                row.insert("f_theta".into(), json!(round_n(pf.theta, 4)));
                row.insert("f_kappa".into(), json!(round_n(pf.kappa, 3)));
                row.insert("f_sigma".into(), json!(round_n(pf.sigma, 4)));
                row.insert("f_s".into(), json!(round_n(pf.s, 4)));
                row.insert("f_n".into(), json!(pf.n));
                row.insert("f_halflife_ms".into(), json!(round_n(pf.halflife_ms, 1)));
                row.insert("hist_b".into(), json!(compact_hist(&sb_flat, 2.6, 28)));
                row.insert("hist_f".into(), json!(compact_hist(&sf_flat, 2.6, 28)));

                for st in strats {
                    let legs = strategy_legs(st, k_burst, k_low, k_set, wing, k_ftg);
                    row.insert(format!("prem_{st}"), json!(round_n(price_from_logn(pb.theta, pb.s * pb.s, &legs), 5)));
                    row.insert(format!("emp_{st}"), json!(round_n(payoff_mean(&sb_flat, &legs), 5)));
                }
                let ftg_legs = vec![(1.0, true, k_ftg)];
                row.insert("prem_ftg".into(), json!(round_n(price_from_logn(pf.theta, pf.s * pf.s, &ftg_legs), 5)));
                row.insert("emp_ftg".into(), json!(round_n(payoff_mean(&sf_flat, &ftg_legs), 5)));

                let x0 = k_burst.max(0.05).ln();
                let t0 = 0.25;
                let (m1, v1) = ou_moments(x0, &pb, t0);
                let (m2, v2) = ou_moments(x0, &pb, 2.0 * t0);
                let call_leg = vec![(1.0, true, k_burst)];
                let cal = price_from_logn(m2, v2, &call_leg) - price_from_logn(m1, v1, &call_leg);
                let (am, eu) = binomial_ou(x0, &pb, t0, k_burst, 60);
                row.insert("calendar".into(), json!(round_n(cal, 5)));
                row.insert("american".into(), json!(round_n(am, 5)));
                row.insert("european_tree".into(), json!(round_n(eu, 5)));
                row.insert("eu_black".into(), json!(round_n(price_from_logn(m1, v1, &call_leg), 5)));
                row.insert("adaptivity_premium".into(), json!(round_n((am - eu).max(0.0), 5)));

                let f_emp = mean(&sb_flat);
                let ivs: Vec<Option<f64>> = smile_ks
                    .iter()
                    .map(|&kv| {
                        let c_emp = sb_flat.iter().map(|&s| (s - kv).max(0.0)).sum::<f64>() / sb_flat.len() as f64;
                        round_opt(implied_vol(c_emp, f_emp, kv), 4)
                    })
                    .collect();
                smiles.insert(
                    amp_str,
                    json!({
                        "K": smile_ks,
                        "iv": ivs,
                        "model": round_n(pb.s, 4),
                    }),
                );

                arm_rows.push(Value::Object(row));
            }

            if arm_rows.is_empty() {
                continue;
            }

            let amax_s = fit_amps.iter().copied().fold(0.5f64, f64::max);
            let uniq_a: BTreeSet<i64> = fit_amps.iter().map(|&v| (v * 100.0).round() as i64).collect();
            let deg = if uniq_a.len() >= 4 {
                2
            } else if uniq_a.len() >= 2 {
                1
            } else {
                0
            };
            let mut grid = Vec::new();
            if amax_s > 0.0 {
                let mut gv = 0.0;
                while gv <= amax_s + 1e-9 {
                    grid.push(round_n(gv, 2));
                    gv += 0.05;
                }
                if grid.len() < 2 {
                    grid = vec![0.0, round_n(amax_s, 2)];
                }
            } else {
                grid.push(0.0);
            }

            let fit_col = |vals: &[f64]| -> Vec<f64> {
                if deg == 0 {
                    vec![round_n(mean(vals), 5)]
                } else {
                    polyfit(&fit_amps, vals, deg, Some(&fit_w))
                        .into_iter()
                        .map(|c| round_n(c, 5))
                        .collect()
                }
            };

            let shz_int = sr.stim_hz.round() as i64;
            series_out.push(json!({
                "id": sr.id,
                "hemisphere": hemi,
                "pair": sr.pair,
                "contacts": sr.contacts,
                "stim_hz": sr.stim_hz,
                "ftg_center_hz": sr.ftg_center_hz,
                "beta_peak_hz": sr.beta_peak_hz,
                "rec_id": sr.rec_id,
                "label": format!("{} · {shz_int}Hz", sr.pair),
                "K": {
                    "burst": k_burst,
                    "low": k_low,
                    "set": k_set,
                    "ceiling_add": 0.6,
                    "wing": wing,
                    "ftg": k_ftg,
                },
                "arms": arm_rows,
                "smiles": smiles,
                "curves": {
                    "amax": round_n(amax_s, 2),
                    "grid": grid,
                    "b_theta": fit_col(&fit_bth),
                    "b_s": fit_col(&fit_bs),
                    "f_theta": fit_col(&fit_fth),
                    "f_s": fit_col(&fit_fs),
                },
            }));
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
            }),
        );
    }

    json!({
        "spec": {
            "fs_hz": FS,
            "settle_samples": SETTLE,
            "dec": DEC,
            "dt_s": DT,
            "ftg_hw_hz": ftg_hw,
            "hist_xmax": 2.6,
            "hist_bins": 28,
            "chain_ks": chain_ks,
        },
        "default_params": {
            "hemisphere": "Left",
            "stim_rate_filter": "ALL",
            "strategy": "call",
            "T": 0.25,
            "k_burst_mult": 1.0,
            "k_low": 0.5,
            "k_set": 0.7,
            "wing": 0.25,
            "w_ftg": 0.5,
            "w_energy": 0.02,
            "steps": 10,
        },
        "hemispheres": hemis_out,
    })
}
