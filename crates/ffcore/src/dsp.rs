//! Core DSP, spectral analysis, filtering, statistics, and optimization primitives
//! matching scipy/numpy conventions used in Titra.

use nalgebra::{DMatrix, DVector};
use rustfft::{num_complex::Complex, FftPlanner};
use std::f64::consts::PI;

pub const BW_Q: [f64; 2] = [0.5411961, 1.3065630];

#[inline]
pub fn round_n(v: f64, ndigits: i32) -> f64 {
    if !v.is_finite() {
        return 0.0;
    }
    let scale = 10f64.powi(ndigits);
    (v * scale).round() / scale
}

#[inline]
pub fn round_opt(v: f64, ndigits: i32) -> Option<f64> {
    if v.is_finite() {
        Some(round_n(v, ndigits))
    } else {
        None
    }
}

pub fn round_vec(arr: &[f64], ndigits: i32) -> Vec<f64> {
    arr.iter().map(|&v| round_n(v, ndigits)).collect()
}

pub fn mean(x: &[f64]) -> f64 {
    if x.is_empty() {
        return 0.0;
    }
    x.iter().sum::<f64>() / x.len() as f64
}

pub fn variance(x: &[f64]) -> f64 {
    if x.len() < 2 {
        return 0.0;
    }
    let m = mean(x);
    x.iter().map(|&v| (v - m) * (v - m)).sum::<f64>() / x.len() as f64
}

pub fn std_dev(x: &[f64]) -> f64 {
    variance(x).sqrt()
}

/// Linear-interpolated percentile (0..=100), identical to `numpy.percentile`.
pub fn percentile(x: &[f64], q: f64) -> f64 {
    let mut vals: Vec<f64> = x.iter().copied().filter(|v| v.is_finite()).collect();
    if vals.is_empty() {
        return f64::NAN;
    }
    vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    percentile_sorted(&vals, q)
}

pub fn percentile_sorted(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    let q = q.clamp(0.0, 100.0);
    let pos = (q / 100.0) * (sorted.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    if lo == hi {
        sorted[lo]
    } else {
        let frac = pos - lo as f64;
        sorted[lo] * (1.0 - frac) + sorted[hi] * frac
    }
}

pub fn median(x: &[f64]) -> f64 {
    percentile(x, 50.0)
}

/// Periodic Hann window (matching `scipy.signal.windows.hann(N, sym=False)` and `0.5 - 0.5*cos(2*pi*i/N)`).
pub fn hann_periodic(n: usize) -> Vec<f64> {
    if n == 0 {
        return Vec::new();
    }
    (0..n)
        .map(|i| 0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos())
        .collect()
}

/// Symmetric Hann window (matching `numpy.hanning(N)`).
pub fn hann_symmetric(n: usize) -> Vec<f64> {
    if n <= 1 {
        return vec![1.0; n];
    }
    let denom = (n - 1) as f64;
    (0..n)
        .map(|i| 0.5 - 0.5 * (2.0 * PI * i as f64 / denom).cos())
        .collect()
}

/// Compute one-sided real FFT power magnitude squared `|rfft(x)|^2` (length `n/2 + 1`).
pub fn rfft_mag2(x: &[f64]) -> Vec<f64> {
    let n = x.len();
    if n == 0 {
        return Vec::new();
    }
    let mut planner = FftPlanner::<f64>::new();
    let fft = planner.plan_fft_forward(n);
    let mut buf: Vec<Complex<f64>> = x.iter().map(|&v| Complex::new(v, 0.0)).collect();
    fft.process(&mut buf);
    buf.iter()
        .take(n / 2 + 1)
        .map(|c| c.re * c.re + c.im * c.im)
        .collect()
}

/// Welch PSD matching `scipy.signal.welch(x, fs=fs, nperseg=nperseg, noverlap=noverlap, detrend='constant', scaling='density')`.
pub fn welch(x: &[f64], fs: f64, nperseg: usize, noverlap: usize) -> (Vec<f64>, Vec<f64>) {
    let n = x.len();
    if n == 0 || nperseg == 0 {
        return (Vec::new(), Vec::new());
    }
    let nperseg = nperseg.min(n);
    let noverlap = noverlap.min(nperseg.saturating_sub(1));
    let step = (nperseg - noverlap).max(1);
    let win = hann_periodic(nperseg);
    let win_s2: f64 = win.iter().map(|w| w * w).sum();
    let scale = 1.0 / (fs * win_s2.max(1e-18));
    let n_freqs = nperseg / 2 + 1;

    let mut planner = FftPlanner::<f64>::new();
    let fft = planner.plan_fft_forward(nperseg);
    let mut buf = vec![Complex::new(0.0, 0.0); nperseg];
    let mut acc = vec![0.0f64; n_freqs];
    let mut count = 0usize;

    let mut pos = 0usize;
    while pos + nperseg <= n {
        let seg = &x[pos..pos + nperseg];
        let m = mean(seg);
        for i in 0..nperseg {
            buf[i] = Complex::new((seg[i] - m) * win[i], 0.0);
        }
        fft.process(&mut buf);
        for k in 0..n_freqs {
            let p = (buf[k].re * buf[k].re + buf[k].im * buf[k].im) * scale;
            acc[k] += p;
        }
        count += 1;
        pos += step;
    }

    if count > 0 {
        let inv_c = 1.0 / count as f64;
        for k in 0..n_freqs {
            acc[k] *= inv_c;
        }
        // One-sided doubling for non-DC, non-Nyquist bins
        let last_double = if nperseg % 2 == 0 {
            n_freqs.saturating_sub(1)
        } else {
            n_freqs
        };
        for k in 1..last_double {
            acc[k] *= 2.0;
        }
    }

    let freqs: Vec<f64> = (0..n_freqs)
        .map(|k| k as f64 * fs / nperseg as f64)
        .collect();
    (freqs, acc)
}

/// STFT spectrogram matching `scipy.signal.spectrogram(x, fs=fs, nperseg=nperseg, noverlap=noverlap, mode='psd')`.
/// Returns `(freqs, times, sxx)` where `sxx` is `n_freqs x n_times`.
pub fn spectrogram(
    x: &[f64],
    fs: f64,
    nperseg: usize,
    noverlap: usize,
) -> (Vec<f64>, Vec<f64>, Vec<Vec<f64>>) {
    let n = x.len();
    if n == 0 || nperseg == 0 {
        return (Vec::new(), Vec::new(), Vec::new());
    }
    let nperseg = nperseg.min(n);
    let noverlap = noverlap.min(nperseg.saturating_sub(1));
    let step = (nperseg - noverlap).max(1);
    let win = hann_periodic(nperseg);
    let win_s2: f64 = win.iter().map(|w| w * w).sum();
    let scale = 1.0 / (fs * win_s2.max(1e-18));
    let n_freqs = nperseg / 2 + 1;

    let mut planner = FftPlanner::<f64>::new();
    let fft = planner.plan_fft_forward(nperseg);
    let mut buf = vec![Complex::new(0.0, 0.0); nperseg];

    let n_times = if n >= nperseg {
        (n - nperseg) / step + 1
    } else {
        0
    };
    let mut sxx = vec![vec![0.0f64; n_times]; n_freqs];
    let mut times = Vec::with_capacity(n_times);

    let last_double = if nperseg % 2 == 0 {
        n_freqs.saturating_sub(1)
    } else {
        n_freqs
    };

    for ti in 0..n_times {
        let pos = ti * step;
        let seg = &x[pos..pos + nperseg];
        let m = mean(seg);
        for i in 0..nperseg {
            buf[i] = Complex::new((seg[i] - m) * win[i], 0.0);
        }
        fft.process(&mut buf);
        times.push((pos as f64 + 0.5 * nperseg as f64) / fs);
        for k in 0..n_freqs {
            let mut p = (buf[k].re * buf[k].re + buf[k].im * buf[k].im) * scale;
            if k >= 1 && k < last_double {
                p *= 2.0;
            }
            sxx[k][ti] = p;
        }
    }

    let freqs: Vec<f64> = (0..n_freqs)
        .map(|k| k as f64 * fs / nperseg as f64)
        .collect();
    (freqs, times, sxx)
}

/// Analytic signal via FFT Hilbert transform matching `scipy.signal.hilbert`.
pub fn hilbert(x: &[f64]) -> Vec<Complex<f64>> {
    let n = x.len();
    if n == 0 {
        return Vec::new();
    }
    let mut planner = FftPlanner::<f64>::new();
    let fft_fwd = planner.plan_fft_forward(n);
    let fft_inv = planner.plan_fft_inverse(n);
    let mut buf: Vec<Complex<f64>> = x.iter().map(|&v| Complex::new(v, 0.0)).collect();
    fft_fwd.process(&mut buf);

    if n % 2 == 0 {
        for k in 1..(n / 2) {
            buf[k] *= 2.0;
        }
        for k in (n / 2 + 1)..n {
            buf[k] = Complex::new(0.0, 0.0);
        }
    } else {
        for k in 1..=((n - 1) / 2) {
            buf[k] *= 2.0;
        }
        for k in ((n + 1) / 2)..n {
            buf[k] = Complex::new(0.0, 0.0);
        }
    }

    fft_inv.process(&mut buf);
    let inv_n = 1.0 / n as f64;
    for c in &mut buf {
        *c *= inv_n;
    }
    buf
}

/// Single RBJ biquad section `[b0, b1, b2, 1.0, a1, a2]`.
pub fn rbj_biquad(is_lp: bool, f: f64, q: f64, fs: f64) -> [f64; 6] {
    let f = f.clamp(0.5, 0.48 * fs);
    let w0 = 2.0 * PI * f / fs;
    let c = w0.cos();
    let al = w0.sin() / (2.0 * q);
    let b = if is_lp {
        [(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0]
    } else {
        [(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0]
    };
    let a0 = 1.0 + al;
    [b[0] / a0, b[1] / a0, b[2] / a0, 1.0, -2.0 * c / a0, (1.0 - al) / a0]
}

/// Causal 4th-order Butterworth-like RBJ bandpass (2 HP + 2 LP biquads), matching `nr_risk.py` / `nr_options.py`.
pub fn rbj_bandpass(lo: f64, hi: f64, fs: f64) -> Vec<[f64; 6]> {
    let lo = lo.clamp(1.0, 0.45 * fs);
    let hi = hi.clamp(lo + 1.0, 0.48 * fs);
    let mut sos = Vec::with_capacity(4);
    for &q in &BW_Q {
        sos.push(rbj_biquad(false, lo, q, fs));
    }
    for &q in &BW_Q {
        sos.push(rbj_biquad(true, hi, q, fs));
    }
    sos
}

/// Direct-Form-II Transposed SOS filter (`scipy.signal.sosfilt`).
pub fn sosfilt(sos: &[[f64; 6]], x: &[f64]) -> Vec<f64> {
    let mut y = x.to_vec();
    for s in sos {
        let (b0, b1, b2, a1, a2) = (s[0], s[1], s[2], s[4], s[5]);
        let mut z1 = 0.0f64;
        let mut z2 = 0.0f64;
        for sample in &mut y {
            let xi = *sample;
            let yi = b0 * xi + z1;
            z1 = b1 * xi - a1 * yi + z2;
            z2 = b2 * xi - a2 * yi;
            *sample = yi;
        }
    }
    y
}

/// Zero-phase forward-backward SOS filter with odd-symmetric edge padding.
pub fn sosfiltfilt(sos: &[[f64; 6]], x: &[f64]) -> Vec<f64> {
    let n = x.len();
    if n < 8 {
        return x.to_vec();
    }
    let pad = (3 * (sos.len() * 2 + 1)).min(n - 1);
    let mut padded = Vec::with_capacity(n + 2 * pad);
    for i in (1..=pad).rev() {
        padded.push(2.0 * x[0] - x[i]);
    }
    padded.extend_from_slice(x);
    for i in 1..=pad {
        padded.push(2.0 * x[n - 1] - x[n - 1 - i]);
    }
    let mut fwd = sosfilt(sos, &padded);
    fwd.reverse();
    let mut bwd = sosfilt(sos, &fwd);
    bwd.reverse();
    bwd[pad..pad + n].to_vec()
}

/// Causal moving RMS matching `_mov_rms(y, n)` in `nr_risk.py` & `nr_options.py`:
/// `sqrt(2 * mean(y[max(0,i-n+1)..=i]^2 with zero padding for i < n-1))`.
pub fn mov_rms(y: &[f64], n: usize) -> Vec<f64> {
    let n = n.max(2);
    let mut out = Vec::with_capacity(y.len());
    let mut acc = 0.0f64;
    let inv_n = 1.0 / n as f64;
    for i in 0..y.len() {
        acc += y[i] * y[i];
        if i >= n {
            acc -= y[i - n] * y[i - n];
        }
        out.push((2.0 * (acc * inv_n).max(0.0)).sqrt());
    }
    out
}

/// Unwrap phase in radians (matching `numpy.unwrap`).
pub fn unwrap_phase(phase: &[f64]) -> Vec<f64> {
    if phase.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(phase.len());
    out.push(phase[0]);
    let mut offset = 0.0;
    for i in 1..phase.len() {
        let mut diff = phase[i] - phase[i - 1];
        while diff > PI {
            offset -= 2.0 * PI;
            diff -= 2.0 * PI;
        }
        while diff < -PI {
            offset += 2.0 * PI;
            diff += 2.0 * PI;
        }
        out.push(phase[i] + offset);
    }
    out
}

/// 1/f-corrected beta peak (13-30 Hz), matching `_find_beta_peak` / `_beta_peak`.
pub fn find_beta_peak(x: &[f64], fs: f64) -> f64 {
    if x.len() < 500 {
        return 20.0;
    }
    let nperseg = x.len().min(500);
    let (f, p) = welch(x, fs, nperseg, nperseg / 2);
    let mut fit_x = Vec::new();
    let mut fit_y = Vec::new();
    for (&fi, &pi) in f.iter().zip(p.iter()) {
        if (3.0..=45.0).contains(&fi) && !(12.0..=32.0).contains(&fi) {
            fit_x.push(fi.max(1e-3).log10());
            fit_y.push(pi.max(1e-12).log10());
        }
    }
    if fit_x.len() < 4 {
        let mut best_f = 20.0;
        let mut best_p = -1.0;
        for (&fi, &pi) in f.iter().zip(p.iter()) {
            if (13.0..=30.0).contains(&fi) && pi > best_p {
                best_p = pi;
                best_f = fi;
            }
        }
        return best_f;
    }
    let coef = polyfit(&fit_x, &fit_y, 1, None);
    let mut best_f = 20.0;
    let mut best_res = f64::NEG_INFINITY;
    for (&fi, &pi) in f.iter().zip(p.iter()) {
        if (13.0..=30.0).contains(&fi) {
            let lf = fi.max(1e-3).log10();
            let res = pi.max(1e-12).log10() - polyval(&coef, lf);
            if res > best_res {
                best_res = res;
                best_f = fi;
            }
        }
    }
    best_f
}

/// Polynomial fit of degree `deg` (highest power first, matching `numpy.polyfit`), optional weights `w`.
pub fn polyfit(x: &[f64], y: &[f64], deg: usize, w: Option<&[f64]>) -> Vec<f64> {
    let n = x.len().min(y.len());
    if n == 0 {
        return vec![0.0; deg + 1];
    }
    let cols = deg + 1;
    let mut a = DMatrix::<f64>::zeros(n, cols);
    let mut b = DVector::<f64>::zeros(n);
    for i in 0..n {
        let wi = w.and_then(|ww| ww.get(i).copied()).unwrap_or(1.0);
        b[i] = y[i] * wi;
        for j in 0..cols {
            let pow = (deg - j) as i32;
            a[(i, j)] = x[i].powi(pow) * wi;
        }
    }
    let svd = a.svd(true, true);
    match svd.solve(&b, 1e-12) {
        Ok(sol) => sol.iter().copied().collect(),
        Err(_) => {
            let mut out = vec![0.0; cols];
            out[cols - 1] = mean(y);
            out
        }
    }
}

/// Evaluate polynomial with highest power first (matching `numpy.polyval`).
pub fn polyval(coefs: &[f64], x: f64) -> f64 {
    let mut acc = 0.0;
    for &c in coefs {
        acc = acc * x + c;
    }
    acc
}

/// Complementary error function (Abramowitz & Stegun 7.1.26, max error 1.5e-7).
pub fn erfc(x: f64) -> f64 {
    let ax = x.abs();
    let t = 1.0 / (1.0 + 0.5 * ax);
    let tau = t
        * (-ax * ax
            - 1.26551223
            + t * (1.00002368
                + t * (0.37409196
                    + t * (0.09678418
                        + t * (-0.18628806
                            + t * (0.27886807
                                + t * (-1.13520398
                                    + t * (1.48851587
                                        + t * (-0.82215223 + t * 0.17087277)))))))))
            .exp();
    if x >= 0.0 {
        tau
    } else {
        2.0 - tau
    }
}

/// Standard normal CDF Φ(x).
pub fn norm_cdf(x: f64) -> f64 {
    0.5 * erfc(-x / std::f64::consts::SQRT_2)
}

/// Survival function `1 - chi2.cdf(x, df=1)` = `erfc(sqrt(x / 2))`.
pub fn chi2_sf_1df(x: f64) -> f64 {
    if x <= 0.0 {
        1.0
    } else {
        erfc((x * 0.5).sqrt())
    }
}

/// Brent's root finder on `[a, b]` matching `scipy.optimize.brentq`.
pub fn brentq<F: Fn(f64) -> f64>(f: F, mut a: f64, mut b: f64, tol: f64, max_iter: usize) -> Option<f64> {
    let mut fa = f(a);
    let mut fb = f(b);
    if !fa.is_finite() || !fb.is_finite() || fa * fb > 0.0 {
        return None;
    }
    let mut c = a;
    let mut fc = fa;
    let mut d = b - a;
    let mut e = d;

    for _ in 0..max_iter {
        if fb * fc > 0.0 {
            c = a;
            fc = fa;
            d = b - a;
            e = d;
        }
        if fc.abs() < fb.abs() {
            a = b;
            b = c;
            c = a;
            fa = fb;
            fb = fc;
            fc = fa;
        }
        let tol1 = 2.0 * f64::EPSILON * b.abs() + 0.5 * tol;
        let xm = 0.5 * (c - b);
        if xm.abs() <= tol1 || fb == 0.0 {
            return Some(b);
        }
        if e.abs() >= tol1 && fa.abs() > fb.abs() {
            let s = fb / fa;
            let (p, q) = if (a - c).abs() < 1e-15 {
                (2.0 * xm * s, 1.0 - s)
            } else {
                let q0 = fa / fc;
                let r = fb / fc;
                (
                    s * (2.0 * xm * q0 * (q0 - r) - (b - a) * (r - 1.0)),
                    (q0 - 1.0) * (r - 1.0) * (s - 1.0),
                )
            };
            let (p, q) = if p > 0.0 { (p, -q) } else { (-p, q) };
            if 2.0 * p < (3.0 * xm * q - (tol1 * q).abs()).min((e * q).abs()) {
                e = d;
                d = p / q;
            } else {
                d = xm;
                e = d;
            }
        } else {
            d = xm;
            e = d;
        }
        a = b;
        fa = fb;
        if d.abs() > tol1 {
            b += d;
        } else {
            b += if xm > 0.0 { tol1 } else { -tol1 };
        }
        fb = f(b);
    }
    Some(b)
}

/// Nelder-Mead derivative-free minimizer with optional box bounds.
pub fn nelder_mead<F: Fn(&[f64]) -> f64>(
    f: F,
    x0: &[f64],
    bounds: Option<&[(Option<f64>, Option<f64>)]>,
    max_iter: usize,
) -> (Vec<f64>, f64) {
    let n = x0.len();
    let clamp = |v: &mut [f64]| {
        if let Some(bs) = bounds {
            for i in 0..n {
                if let Some(lo) = bs[i].0 {
                    if v[i] < lo {
                        v[i] = lo;
                    }
                }
                if let Some(hi) = bs[i].1 {
                    if v[i] > hi {
                        v[i] = hi;
                    }
                }
            }
        }
    };

    let mut simplex: Vec<Vec<f64>> = Vec::with_capacity(n + 1);
    let mut start = x0.to_vec();
    clamp(&mut start);
    simplex.push(start.clone());
    for i in 0..n {
        let mut p = start.clone();
        let step = if p[i].abs() > 1e-4 { 0.08 * p[i].abs() } else { 0.05 };
        p[i] += step;
        clamp(&mut p);
        simplex.push(p);
    }
    let mut fvals: Vec<f64> = simplex.iter().map(|p| f(p)).collect();

    for _ in 0..max_iter {
        let mut order: Vec<usize> = (0..=n).collect();
        order.sort_by(|&i, &j| {
            fvals[i]
                .partial_cmp(&fvals[j])
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let best = order[0];
        let worst = order[n];
        let second_worst = order[n - 1];

        if (fvals[worst] - fvals[best]).abs() < 1e-10 {
            break;
        }

        let mut centroid = vec![0.0; n];
        for &idx in &order[..n] {
            for j in 0..n {
                centroid[j] += simplex[idx][j];
            }
        }
        for c in &mut centroid {
            *c /= n as f64;
        }

        // Reflection
        let mut xr = vec![0.0; n];
        for j in 0..n {
            xr[j] = centroid[j] + (centroid[j] - simplex[worst][j]);
        }
        clamp(&mut xr);
        let fr = f(&xr);

        if fr < fvals[second_worst] && fr >= fvals[best] {
            simplex[worst] = xr;
            fvals[worst] = fr;
            continue;
        }
        if fr < fvals[best] {
            // Expansion
            let mut xe = vec![0.0; n];
            for j in 0..n {
                xe[j] = centroid[j] + 2.0 * (xr[j] - centroid[j]);
            }
            clamp(&mut xe);
            let fe = f(&xe);
            if fe < fr {
                simplex[worst] = xe;
                fvals[worst] = fe;
            } else {
                simplex[worst] = xr;
                fvals[worst] = fr;
            }
            continue;
        }
        // Contraction
        let mut xc = vec![0.0; n];
        for j in 0..n {
            xc[j] = centroid[j] + 0.5 * (simplex[worst][j] - centroid[j]);
        }
        clamp(&mut xc);
        let fc = f(&xc);
        if fc < fvals[worst] {
            simplex[worst] = xc;
            fvals[worst] = fc;
            continue;
        }
        // Shrink
        let b_pt = simplex[best].clone();
        for &idx in &order[1..] {
            for j in 0..n {
                simplex[idx][j] = b_pt[j] + 0.5 * (simplex[idx][j] - b_pt[j]);
            }
            clamp(&mut simplex[idx]);
            fvals[idx] = f(&simplex[idx]);
        }
    }

    let mut best_i = 0;
    for i in 1..=n {
        if fvals[i] < fvals[best_i] {
            best_i = i;
        }
    }
    (simplex[best_i].clone(), fvals[best_i])
}

#[derive(Clone, Debug)]
pub struct AmpSegment {
    pub start: usize,
    pub n: usize,
    pub amp: f64,
}

/// Split a time-domain recording into contiguous constant-amplitude segments (0.1 mA quantization).
pub fn segment_amplitude_runs(
    n_samples: usize,
    fs: f64,
    amp_t: &[f64],
    amp_ma: &[f64],
) -> Vec<AmpSegment> {
    if amp_t.is_empty() || amp_ma.is_empty() {
        return vec![AmpSegment {
            start: 0,
            n: n_samples,
            amp: 0.0,
        }];
    }
    let m = amp_t.len().min(amp_ma.len());
    let q_amp: Vec<f64> = amp_ma[..m].iter().map(|&v| round_n(v, 1)).collect();
    let mut segs = Vec::new();
    let mut cur_amp = q_amp[0];
    let mut cur_start_s = 0.0f64;

    for i in 1..m {
        if (q_amp[i] - cur_amp).abs() >= 0.05 {
            let end_s = amp_t[i];
            let s0 = (cur_start_s * fs).round().max(0.0) as usize;
            let s1 = ((end_s * fs).round().max(0.0) as usize).min(n_samples);
            if s1 > s0 {
                segs.push(AmpSegment {
                    start: s0,
                    n: s1 - s0,
                    amp: cur_amp,
                });
            }
            cur_amp = q_amp[i];
            cur_start_s = end_s;
        }
    }
    let s0 = (cur_start_s * fs).round().max(0.0) as usize;
    if n_samples > s0 {
        segs.push(AmpSegment {
            start: s0,
            n: n_samples - s0,
            amp: cur_amp,
        });
    }
    if segs.is_empty() {
        vec![AmpSegment {
            start: 0,
            n: n_samples,
            amp: q_amp[0],
        }]
    } else {
        segs
    }
}

/// Linear interpolation `np.interp(xq, xp, fp)` with endpoint clamping.
pub fn interp_1d(xq: f64, xp: &[f64], fp: &[f64]) -> f64 {
    if xp.is_empty() || fp.is_empty() {
        return 0.0;
    }
    let n = xp.len().min(fp.len());
    if xq <= xp[0] {
        return fp[0];
    }
    if xq >= xp[n - 1] {
        return fp[n - 1];
    }
    let idx = xp[..n].partition_point(|&v| v < xq);
    if idx == 0 {
        return fp[0];
    }
    if idx >= n {
        return fp[n - 1];
    }
    let x0 = xp[idx - 1];
    let x1 = xp[idx];
    let denom = x1 - x0;
    if denom.abs() < 1e-12 {
        fp[idx - 1]
    } else {
        let t = (xq - x0) / denom;
        fp[idx - 1] + t * (fp[idx] - fp[idx - 1])
    }
}

/// Uniformly spaced indices from `0` to `n` inclusive (matching `np.linspace(0, n, k+1, dtype=int)`).
pub fn linspace_usize(start: usize, end: usize, count: usize) -> Vec<usize> {
    if count == 0 {
        return Vec::new();
    }
    if count == 1 {
        return vec![start];
    }
    let span = end as f64 - start as f64;
    (0..count)
        .map(|i| (start as f64 + span * (i as f64) / ((count - 1) as f64)).floor() as usize)
        .collect()
}
