pub mod citations;
pub mod dsp;
pub mod game;
pub mod ingest;
pub mod options;
pub mod parser;
pub mod report;
pub mod risk;
pub mod weave;

use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct RawSignal {
    pub time_domain_uv: Vec<f64>,
    pub fs_hz: f64,
    pub amp_t: Vec<f64>,
    pub amp_ma: Vec<f64>,
}

#[derive(Clone, Debug)]
pub struct FullStore {
    pub payload: Value,
    pub raw_signals: HashMap<String, RawSignal>,
    pub raw_json: Value,
}

/// Build the default widget selection matching `nr_widget.py::_default_selection`.
pub fn default_selection(payload: &Value) -> Value {
    let recs = payload
        .get("recordings")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let first_stream = recs
        .iter()
        .find(|r| r.get("source").and_then(|s| s.as_str()) == Some("BrainSenseTimeDomain"));
    let first_rec = first_stream.or_else(|| recs.first());

    let hemi = first_rec
        .and_then(|r| r.get("hemisphere").and_then(|s| s.as_str()))
        .unwrap_or("Left")
        .to_string();

    let all_contacts = parser::all_contacts_with_data(payload);
    let all_pairs: Vec<String> = payload
        .get("montage")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|m| m.get("id").and_then(|s| s.as_str()).map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let all_rec_ids: Vec<String> = recs
        .iter()
        .filter_map(|r| r.get("id").and_then(|s| s.as_str()).map(|s| s.to_string()))
        .collect();

    let stim_rate = first_rec
        .and_then(|r| r.get("stim_rate_hz").and_then(|v| v.as_f64()))
        .filter(|&v| v > 0.0)
        .or_else(|| {
            payload
                .get("config")
                .and_then(|c| c.get("default_stim_rate_hz"))
                .and_then(|v| v.as_f64())
        })
        .unwrap_or(145.0);

    let ftg_bw = payload
        .get("config")
        .and_then(|c| c.get("ftg_half_bw_hz"))
        .and_then(|v| v.as_f64())
        .unwrap_or(4.0);

    json!({
        "hemisphere": hemi,
        "contacts": all_contacts,
        "pairs": all_pairs,
        "recordings": all_rec_ids,
        "selected_nodes": ["input_main"],
        "selected_band": "both",
        "stim_rate_hz": stim_rate,
        "ftg_half_bw_hz": ftg_bw,
        "freq_window_hz": Value::Null,
        "time_window_s": Value::Null,
        "json_paths": ["DeviceInformation.Final", "LeadConfiguration.Final"],
        "gt_params": {
            "hemisphere": hemi,
            "stim_rate_filter": "ALL",
            "wb": 1.0,
            "wf": 0.6,
            "we": 0.5,
            "tau": 2.0,
            "ftg_safe": 4.0,
            "algo": "thompson",
            "budget": 60
        },
        "gt_selected_arms": [],
        "gt_bandit_live": {},
        "risk_params": {
            "hemisphere": hemi,
            "stim_rate_filter": "ALL",
            "target": "beta",
            "alpha": 0.99,
            "horizon": 60.0,
            "kappa": 0.6,
            "eps": 0.10,
            "metric": "CVaR"
        },
        "risk_selected_arms": [],
        "opt_params": {
            "hemisphere": hemi,
            "stim_rate_filter": "ALL",
            "strategy": "call",
            "T": 0.25,
            "k_burst_mult": 1.0,
            "k_low": 0.5,
            "k_set": 0.7,
            "wing": 0.25,
            "w_ftg": 0.5,
            "w_energy": 0.02,
            "steps": 10
        },
        "opt_selected_arms": [],
        "gsp_params": {
            "hemisphere": hemi,
            "stim_rate_filter": "ALL",
            "sigma": 2.0,
            "series_id": "",
            "phase_band": "ftg",
            "node_size_metric": "local_ftg"
        },
        "gsp_selected_node_idx": Value::Null
    })
}
