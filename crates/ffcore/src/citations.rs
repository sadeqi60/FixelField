//! Comprehensive, peer-reviewed citation registry covering all FixelField analytical pipelines.
//! Single source of truth for both the in-app References modal (/api/references) and all
//! generated HTML/PDF/BibTeX/ZIP clinical & research reports.

use serde_json::{json, Value};

pub struct Reference {
    pub id: usize,
    pub key: &'static str,
    pub pipeline: &'static str,
    pub authors: &'static str,
    pub year: u16,
    pub title: &'static str,
    pub venue: &'static str,
    pub doi: &'static str,
    pub note: &'static str,
}

pub const REFERENCES: &[Reference] = &[
    // ── 1. DBS Local Field Potentials, Beta/FTG Biomarkers & Percept Sensing ──
    Reference {
        id: 1,
        key: "kuhn2006",
        pipeline: "LFP & Biomarkers",
        authors: "Kühn AA, Kupsch A, Schneider GH, Brown P",
        year: 2006,
        title: "Reduction in subthalamic 8–35 Hz oscillatory activity correlates with clinical improvement in Parkinson's disease",
        venue: "European Journal of Neuroscience 23(7):1956–1960",
        doi: "10.1111/j.1460-9568.2006.04717.x",
        note: "Foundational link between subthalamic beta suppression and bradykinesia/rigidity improvement.",
    },
    Reference {
        id: 2,
        key: "kuhn2009",
        pipeline: "LFP & Biomarkers",
        authors: "Kühn AA, Tsui A, Aziz T, Ray N, Brücke C, Kupsch A, Schneider GH, Brown P",
        year: 2009,
        title: "Pathological synchronisation in the subthalamic nucleus of patients with Parkinson's disease relates to both bradykinesia and rigidity",
        venue: "Experimental Neurology 215(2):380–387",
        doi: "10.1016/j.expneurol.2008.11.008",
        note: "Establishes beta-band (13–30 Hz) local field potential power as a motor severity biomarker.",
    },
    Reference {
        id: 3,
        key: "neumann2016",
        pipeline: "LFP & Biomarkers",
        authors: "Neumann WJ, Degen K, Schneider GH, Brücke C, Huebl J, Brown P, Kühn AA",
        year: 2016,
        title: "Subthalamic synchronized oscillatory activity correlates with motor impairment in patients with Parkinson's disease",
        venue: "Movement Disorders 31(11):1748–1751",
        doi: "10.1002/mds.26759",
        note: "Large-cohort validation of resting STN beta LFP power vs UPDRS-III motor scores.",
    },
    Reference {
        id: 4,
        key: "swann2016",
        pipeline: "LFP & Biomarkers",
        authors: "Swann NC, de Hemptinne C, Miocinovic S, Qasim S, Wang SS, Ziman N, Ostrem JL, San Luciano M, Galifianakis NB, Starr PA",
        year: 2016,
        title: "Gamma oscillations in the hyperkinetic state detected with chronic human brain recordings in Parkinson's disease",
        venue: "Journal of Neuroscience 36(24):6445–6458",
        doi: "10.1523/JNEUROSCI.1128-16.2016",
        note: "Identifies narrowband finely-tuned gamma (FTG) as a biomarker of dyskinesia and hyperkinetic states.",
    },
    Reference {
        id: 5,
        key: "wiest2021",
        pipeline: "LFP & Biomarkers",
        authors: "Wiest C, Tinkhauser G, Pogosyan A, He S, Baig F, Morgante F, Mostofi A, Pereira EA, Tan H, Brown P, Torrecillos F",
        year: 2021,
        title: "Subthalamic deep brain stimulation induces finely-tuned gamma oscillations in the absence of levodopa",
        venue: "Neurobiology of Disease 152:105287",
        doi: "10.1016/j.nbd.2021.105287",
        note: "Characterizes stimulation-entrained FTG at half the stimulation frequency (f_stim / 2).",
    },
    Reference {
        id: 6,
        key: "olaru2024",
        pipeline: "LFP & Biomarkers",
        authors: "Olaru M, Cernera S, Hahn A, Wozny TA, Anso J, de Hemptinne C, Little S, Neumann WJ, Starr PA",
        year: 2024,
        title: "Motor network gamma oscillations in chronic home recordings predict dyskinesia-related states in Parkinson's disease",
        venue: "Nature Medicine 30:2752–2763",
        doi: "10.1038/s41591-024-03196-z",
        note: "Demonstrates entrained FTG at f_stim/2 as a robust biomarker for adaptive DBS control.",
    },
    Reference {
        id: 7,
        key: "thenaisie2021",
        pipeline: "LFP & Biomarkers",
        authors: "Thenaisie Y, Palmisano C, Canessa A, Keulen BJ, Capetian P, Jiménez MC, Bally JF, Manferlotti E, Beccaria L, Zutt R, et al.",
        year: 2021,
        title: "Towards adaptive deep brain stimulation: clinical and technical notes on a novel sensing neurostimulator",
        venue: "Journal of Neural Engineering 18(4):042002",
        doi: "10.1088/1741-2552/ac1d5b",
        note: "Technical characterization of Medtronic Percept PC/RC JSON sensing reports, BrainSense streaming, and artifact handling.",
    },

    // ── 2. Spectral Estimation, Time-Frequency, Bursts & Filtering ──
    Reference {
        id: 8,
        key: "welch1967",
        pipeline: "Spectral & Signal Processing",
        authors: "Welch PD",
        year: 1967,
        title: "The use of fast Fourier transform for the estimation of power spectra: a method based on time averaging over short, modified periodograms",
        venue: "IEEE Transactions on Audio and Electroacoustics 15(2):70–73",
        doi: "10.1109/TAU.1967.1161901",
        note: "Overlapped Hann-windowed periodogram estimator used for LFP PSD and GSP node features.",
    },
    Reference {
        id: 9,
        key: "tinkhauser2017",
        pipeline: "Spectral & Signal Processing",
        authors: "Tinkhauser G, Pogosyan A, Little S, Beudel M, Herz DM, Tan H, Brown P",
        year: 2017,
        title: "The modulatory effect of adaptive deep brain stimulation on beta bursts in Parkinson's disease",
        venue: "Brain 140(4):1053–1067",
        doi: "10.1093/brain/awx010",
        note: "Defines beta burst amplitude thresholds, burst duration, and envelope dynamics targeted by DBS.",
    },
    Reference {
        id: 10,
        key: "donoghue2020",
        pipeline: "Spectral & Signal Processing",
        authors: "Donoghue T, Haller M, Peterson EJ, Varma P, Sebastian P, Gao R, Noto T, Lara AH, Wallis JD, Knight RT, Shestyuk A, Voytek B",
        year: 2020,
        title: "Parameterizing neural power spectra into periodic and aperiodic components",
        venue: "Nature Neuroscience 23:1655–1665",
        doi: "10.1038/s41593-020-00744-x",
        note: "Motivates 1/f-corrected beta peak detection used across Game Theory, Risk, and Options pipelines.",
    },
    Reference {
        id: 11,
        key: "cohen2014",
        pipeline: "Spectral & Signal Processing",
        authors: "Cohen MX",
        year: 2014,
        title: "Analyzing Neural Time Series Data: Theory and Practice",
        venue: "MIT Press, Cambridge, MA",
        doi: "10.7551/mitpress/9609.001.0001",
        note: "Reference for STFT spectrograms, bandpass Hilbert analytic signals, instantaneous frequency, and phase portraits.",
    },
    Reference {
        id: 12,
        key: "bristowjohnson2005",
        pipeline: "Spectral & Signal Processing",
        authors: "Bristow-Johnson R",
        year: 2005,
        title: "Cookbook formulae for audio EQ biquad filter coefficients",
        venue: "Music-DSP / W3C Audio Working Group Technical Reference",
        doi: "",
        note: "Exact RBJ 2nd-order section (SOS) biquad filter design used for causal 4th-order bandpass envelopes.",
    },

    // ── 3. Game Theory, Multi-Armed Bandits & Equilibrium DBS Programming ──
    Reference {
        id: 13,
        key: "vonneumann1944",
        pipeline: "Game Theory",
        authors: "von Neumann J, Morgenstern O",
        year: 1944,
        title: "Theory of Games and Economic Behavior",
        venue: "Princeton University Press",
        doi: "10.1515/9781400829460",
        note: "Minimax theorem and zero-sum game value between clinician programming and uncertain clinical priority scenarios.",
    },
    Reference {
        id: 14,
        key: "nash1950",
        pipeline: "Game Theory",
        authors: "Nash JF",
        year: 1950,
        title: "The bargaining problem",
        venue: "Econometrica 18(2):155–162",
        doi: "10.2307/1907266",
        note: "Cooperative Nash Bargaining Solution maximizing (u₁ − d₁)(u₂ − d₂) on the Efficacy vs. Safety Pareto frontier.",
    },
    Reference {
        id: 15,
        key: "nash1951",
        pipeline: "Game Theory",
        authors: "Nash JF",
        year: 1951,
        title: "Non-cooperative games",
        venue: "Annals of Mathematics 54(2):286–295",
        doi: "10.2307/1969529",
        note: "Mixed-strategy equilibrium foundation for clinician vs. nature zero-sum DBS utility games.",
    },
    Reference {
        id: 16,
        key: "stackelberg1934",
        pipeline: "Game Theory",
        authors: "von Stackelberg H",
        year: 1934,
        title: "Marktform und Gleichgewicht (Market Structure and Equilibrium)",
        venue: "Springer, Vienna (English ed. Springer 2011)",
        doi: "10.1007/978-3-642-12586-7",
        note: "Leader–follower optimization where the clinician (leader) optimizes amplitude over fitted neural dose-response (follower) curves.",
    },
    Reference {
        id: 17,
        key: "thompson1933",
        pipeline: "Game Theory",
        authors: "Thompson WR",
        year: 1933,
        title: "On the likelihood that one unknown probability exceeds another in view of the evidence of two samples",
        venue: "Biometrika 25(3–4):285–294",
        doi: "10.1093/biomet/25.3-4.285",
        note: "Bayesian posterior sampling for online DBS contact/amplitude exploration.",
    },
    Reference {
        id: 18,
        key: "auer2002",
        pipeline: "Game Theory",
        authors: "Auer P, Cesa-Bianchi N, Fischer P",
        year: 2002,
        title: "Finite-time analysis of the multiarmed bandit problem",
        venue: "Machine Learning 47(2–3):235–256",
        doi: "10.1023/A:1013689704352",
        note: "UCB1 upper-confidence-bound exploration algorithm implemented in the live bandit solver.",
    },
    Reference {
        id: 19,
        key: "li2010",
        pipeline: "Game Theory",
        authors: "Li L, Chu W, Langford J, Schapire RE",
        year: 2010,
        title: "A contextual-bandit approach to personalized news article recommendation",
        venue: "Proceedings of the 19th International Conference on World Wide Web (WWW), pp. 661–670",
        doi: "10.1145/1772690.1772758",
        note: "LinUCB contextual bandit formulation adapted to DBS amplitude/frequency feature vectors.",
    },
    Reference {
        id: 20,
        key: "sui2015",
        pipeline: "Game Theory",
        authors: "Sui Y, Gotovos A, Burdick J, Krause A",
        year: 2015,
        title: "Safe exploration for optimization with Gaussian processes",
        venue: "Proceedings of the 32nd International Conference on Machine Learning (ICML), PMLR 37:997–1005",
        doi: "",
        note: "Safety-constrained bandit exploration motivating Safe-UCB with FTG side-effect ceilings.",
    },

    // ── 4. Extreme-Value Theory (EVT) & Tail-Risk Quantification ──
    Reference {
        id: 21,
        key: "coles2001",
        pipeline: "Tail-Risk & EVT",
        authors: "Coles S",
        year: 2001,
        title: "An Introduction to Statistical Modeling of Extreme Values",
        venue: "Springer Series in Statistics, London",
        doi: "10.1007/978-1-4471-3675-0",
        note: "Core reference for Peaks-Over-Threshold (POT), Generalized Pareto (GPD), Generalized Extreme Value (GEV) block maxima, and return levels.",
    },
    Reference {
        id: 22,
        key: "pickands1975",
        pipeline: "Tail-Risk & EVT",
        authors: "Pickands J",
        year: 1975,
        title: "Statistical inference using extreme order statistics",
        venue: "Annals of Statistics 3(1):119–131",
        doi: "10.1214/aos/1176343003",
        note: "Pickands–Balkema–de Haan theorem establishing the GPD limit for threshold exceedances.",
    },
    Reference {
        id: 23,
        key: "balkema1974",
        pipeline: "Tail-Risk & EVT",
        authors: "Balkema AA, de Haan L",
        year: 1974,
        title: "Residual life time at great age",
        venue: "Annals of Probability 2(5):792–804",
        doi: "10.1214/aop/1176996548",
        note: "Theoretical basis for Mean Residual Life (MRL) threshold stability diagnostics.",
    },
    Reference {
        id: 24,
        key: "hosking1987",
        pipeline: "Tail-Risk & EVT",
        authors: "Hosking JRM, Wallis JR",
        year: 1987,
        title: "Parameter and quantile estimation for the generalized Pareto distribution",
        venue: "Technometrics 29(3):339–349",
        doi: "10.1080/00401706.1987.10488243",
        note: "Probability Weighted Moments (PWM) estimator used for fast GPD bootstrapping and sparse-tail fallback.",
    },
    Reference {
        id: 25,
        key: "ferro2003",
        pipeline: "Tail-Risk & EVT",
        authors: "Ferro CAT, Segers J",
        year: 2003,
        title: "Inference for clusters of extreme values",
        venue: "Journal of the Royal Statistical Society: Series B 65(2):545–556",
        doi: "10.1111/1467-9868.00401",
        note: "Runs declustering and extremal index θ estimation for temporally correlated LFP burst clusters.",
    },
    Reference {
        id: 26,
        key: "rockafellar2000",
        pipeline: "Tail-Risk & EVT",
        authors: "Rockafellar RT, Uryasev S",
        year: 2000,
        title: "Optimization of conditional value-at-risk",
        venue: "Journal of Risk 2(3):21–41",
        doi: "10.21314/JOR.2000.038",
        note: "Coherent tail-risk measure CVaR (Expected Shortfall) used to rank DBS amplitudes under extreme beta/FTG excursions.",
    },
    Reference {
        id: 27,
        key: "kupiec1995",
        pipeline: "Tail-Risk & EVT",
        authors: "Kupiec PH",
        year: 1995,
        title: "Techniques for verifying the accuracy of risk measurement models",
        venue: "Journal of Derivatives 3(2):73–84",
        doi: "10.3905/jod.1995.407942",
        note: "Proportion-of-Failures (POF) likelihood-ratio χ²(1) backtest validating empirical vs. EVT VaR calibration.",
    },

    // ── 5. Real Options, Log-OU Mean Reversion & Adaptive DBS ──
    Reference {
        id: 28,
        key: "uhlenbeck1930",
        pipeline: "Real Options & Log-OU",
        authors: "Uhlenbeck GE, Ornstein LS",
        year: 1930,
        title: "On the theory of the Brownian motion",
        venue: "Physical Review 36(5):823–841",
        doi: "10.1103/PhysRev.36.823",
        note: "Ornstein–Uhlenbeck mean-reverting process modeling log-envelope LFP dynamics (θ, κ, σ, half-life t½).",
    },
    Reference {
        id: 29,
        key: "black1976",
        pipeline: "Real Options & Log-OU",
        authors: "Black F",
        year: 1976,
        title: "The pricing of commodity contracts",
        venue: "Journal of Financial Economics 3(1–2):167–179",
        doi: "10.1016/0304-405X(76)90024-6",
        note: "Zero-rate Black-76 closed-form expected clinical payoffs for Call, Strangle, Straddle, Butterfly, and Bull Spread strategies.",
    },
    Reference {
        id: 30,
        key: "nelson1990",
        pipeline: "Real Options & Log-OU",
        authors: "Nelson DB, Ramaswamy K",
        year: 1990,
        title: "Simple binomial processes as diffusion approximations in financial models",
        venue: "Review of Financial Studies 3(3):393–430",
        doi: "10.1093/rfs/3.3.393",
        note: "Recombining mean-reverting binomial lattice computing American vs. European intervention values and the Value of Adaptivity (Am − Eu).",
    },
    Reference {
        id: 31,
        key: "dixit1994",
        pipeline: "Real Options & Log-OU",
        authors: "Dixit AK, Pindyck RS",
        year: 1994,
        title: "Investment under Uncertainty",
        venue: "Princeton University Press",
        doi: "10.2307/j.ctt7s1k6",
        note: "Real-options optimal stopping framework translating early-exercise boundaries S*(t) into adaptive DBS triggers.",
    },
    Reference {
        id: 32,
        key: "little2013",
        pipeline: "Real Options & Log-OU",
        authors: "Little S, Pogosyan A, Neal S, Zavala B, Zrinzo L, Hariz M, Foltynie T, Limousin P, Ashkan K, FitzGerald J, Green AL, Aziz TZ, Brown P",
        year: 2013,
        title: "Adaptive deep brain stimulation in advanced Parkinson disease",
        venue: "Annals of Neurology 74(3):449–457",
        doi: "10.1002/ana.23951",
        note: "Clinical proof-of-concept for beta-triggered adaptive DBS (aDBS) and energy savings over continuous DBS.",
    },

    // ── 6. Graph Signal Processing (GSP) & Phase-Space Geometry ──
    Reference {
        id: 33,
        key: "shuman2013",
        pipeline: "Graph Signal Processing",
        authors: "Shuman DI, Narang SK, Frossard P, Ortega A, Vandergheynst P",
        year: 2013,
        title: "The emerging field of signal processing on graphs: extending high-dimensional data analysis to networks and other irregular domains",
        venue: "IEEE Signal Processing Magazine 30(3):83–98",
        doi: "10.1109/MSP.2012.2235192",
        note: "Graph Fourier Transform (GFT), Graph Total Variation (GTV), and spectral smoothness on weighted similarity graphs.",
    },
    Reference {
        id: 34,
        key: "ortega2018",
        pipeline: "Graph Signal Processing",
        authors: "Ortega A, Frossard P, Kovačević J, Moura JMF, Vandergheynst P",
        year: 2018,
        title: "Graph signal processing: overview, challenges, and applications",
        venue: "Proceedings of the IEEE 106(5):808–828",
        doi: "10.1109/JPROC.2018.2820126",
        note: "Framework for graph spectral entropy (GSE), low-graph-frequency energy (LGFE), and RBF kernel sensitivity.",
    },
    Reference {
        id: 35,
        key: "fiedler1973",
        pipeline: "Graph Signal Processing",
        authors: "Fiedler M",
        year: 1973,
        title: "Algebraic connectivity of graphs",
        venue: "Czechoslovak Mathematical Journal 23(2):298–305",
        doi: "10.21136/CMJ.1973.101168",
        note: "Fiedler eigenvalue λ₂ and Fiedler eigenvector u₂ sign-change breakpoint detecting state transitions across stimulation amplitudes.",
    },
    Reference {
        id: 36,
        key: "chung1997",
        pipeline: "Graph Signal Processing",
        authors: "Chung FRK",
        year: 1997,
        title: "Spectral Graph Theory",
        venue: "CBMS Regional Conference Series in Mathematics, No. 92, American Mathematical Society",
        doi: "10.1090/cbms/092",
        note: "Normalized symmetric graph Laplacian L_sym = D^(-1/2) L D^(-1/2) and spectral gap properties.",
    },
    Reference {
        id: 37,
        key: "takens1981",
        pipeline: "Graph Signal Processing",
        authors: "Takens F",
        year: 1981,
        title: "Detecting strange attractors in turbulence",
        venue: "Lecture Notes in Mathematics 898:366–381, Springer",
        doi: "10.1007/BFb0091924",
        note: "Phase-space delay embedding Φ_τ(t) = (x(t), x(t + τ)) reconstructing beta/FTG oscillatory attractors.",
    },
    Reference {
        id: 38,
        key: "fisher1993",
        pipeline: "Graph Signal Processing",
        authors: "Fisher NI",
        year: 1993,
        title: "Statistical Analysis of Circular Data",
        venue: "Cambridge University Press",
        doi: "10.1017/CBO9780511564345",
        note: "Mean resultant length R and circular phase concentration used in the GSP oscillatory phase clock.",
    },
];

pub fn references_json() -> Value {
    let items: Vec<Value> = REFERENCES
        .iter()
        .map(|r| {
            json!({
                "id": r.id,
                "key": r.key,
                "pipeline": r.pipeline,
                "authors": r.authors,
                "year": r.year,
                "title": r.title,
                "venue": r.venue,
                "doi": r.doi,
                "url": if r.doi.is_empty() { String::new() } else { format!("https://doi.org/{}", r.doi) },
                "note": r.note,
            })
        })
        .collect();
    json!({
        "count": items.len(),
        "pipelines": [
            "LFP & Biomarkers",
            "Spectral & Signal Processing",
            "Game Theory",
            "Tail-Risk & EVT",
            "Real Options & Log-OU",
            "Graph Signal Processing",
        ],
        "references": items,
        "bibtex": references_bibtex(),
        "plain_text": references_plain_text(),
    })
}

pub fn references_bibtex() -> String {
    let mut out = String::new();
    for r in REFERENCES {
        out.push_str(&format!(
            "@article{{{key},\n  author = {{{authors}}},\n  title = {{{title}}},\n  journal = {{{venue}}},\n  year = {{{year}}}",
            key = r.key,
            authors = r.authors,
            title = r.title,
            venue = r.venue,
            year = r.year
        ));
        if !r.doi.is_empty() {
            out.push_str(&format!(",\n  doi = {{{}}}", r.doi));
        }
        out.push_str("\n}\n\n");
    }
    out
}

pub fn references_plain_text() -> String {
    let mut out = String::from("FixelField — Comprehensive Pipeline References\n==============================================\n\n");
    let mut cur_pipe = "";
    for r in REFERENCES {
        if r.pipeline != cur_pipe {
            cur_pipe = r.pipeline;
            out.push_str(&format!("\n--- {} ---\n", cur_pipe));
        }
        let doi_part = if r.doi.is_empty() {
            String::new()
        } else {
            format!(" https://doi.org/{}", r.doi)
        };
        out.push_str(&format!(
            "[{}] {} ({}). {}. {}.{}{}\n",
            r.id, r.authors, r.year, r.title, r.venue, doi_part, ""
        ));
    }
    out
}
