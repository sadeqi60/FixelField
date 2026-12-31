//! WebAssembly bindings exposing the FixelField Rust engine (`ffcore`) directly to the browser.
//! Mirrors `ffserver`'s REST API so `web/js/app.js` runs identically on GitHub Pages (WASM)
//! or against the local native `ffserver`.

use base64::Engine;
use ffcore::{citations, default_selection, ingest, report, FullStore};
use serde_json::{json, Value};
use std::path::Path;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct FixelFieldWasm {
    store: Option<FullStore>,
    session_doc: Option<Value>,
    sources: Vec<Value>,
    upload_buf: Option<(String, Vec<u8>)>,
    input_state: Value,
    selection: Value,
}

#[wasm_bindgen]
impl FixelFieldWasm {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self {
            store: None,
            session_doc: None,
            sources: Vec::new(),
            upload_buf: None,
            input_state: json!({
                "data_dir": "",
                "files": [],
                "loaded": "",
                "report": Value::Null,
                "modality": "lfp",
            }),
            selection: default_selection(&json!({})),
        }
    }

    pub fn version(&self) -> String {
        env!("CARGO_PKG_VERSION").to_string()
    }

    pub fn get_state(&self) -> String {
        json!({
            "input_state": self.input_state,
            "capabilities": {
                "wasm": true,
                "rust_backend": true,
                "typst": false,
                "docx": false,
                "html": true,
                "zip": true,
                "csv": true,
                "json": true,
                "svg": true,
            },
            "selection": self.selection,
            "payload": self.store.as_ref().map(|s| s.payload.clone()).unwrap_or_else(|| json!({})),
        })
        .to_string()
    }

    pub fn get_references(&self) -> String {
        citations::references_json().to_string()
    }

    pub fn get_report_html(&self) -> String {
        let payload = self
            .store
            .as_ref()
            .map(|s| s.payload.clone())
            .unwrap_or_else(|| json!({}));
        report::build_html_report(&payload, &json!({}))
    }

    pub fn handle_export(&self, req_json: &str) -> String {
        let req: Value = serde_json::from_str(req_json).unwrap_or_else(|_| json!({}));
        let payload = self
            .store
            .as_ref()
            .map(|s| s.payload.clone())
            .unwrap_or_else(|| json!({}));
        report::build_export(&payload, &req, Path::new("reports")).to_string()
    }

    pub fn handle_input(&mut self, req_json: &str) -> String {
        let req: Value = match serde_json::from_str(req_json) {
            Ok(v) => v,
            Err(e) => {
                return json!({
                    "input_state": {"error": format!("Bad request JSON: {e}")},
                    "payload": Value::Null,
                    "selection": Value::Null,
                })
                .to_string();
            }
        };

        let rid = req.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let action = req.get("action").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let mut st_map = self.input_state.as_object().cloned().unwrap_or_default();
        st_map.insert("id".into(), json!(rid));
        st_map.insert("action".into(), json!(action));
        st_map.insert("error".into(), json!(""));

        let mut payload_changed = false;
        let ftg_bw = self
            .selection
            .get("ftg_half_bw_hz")
            .and_then(|v| v.as_f64())
            .unwrap_or(4.0);

        let outcome: Result<(), String> = (|| {
            match action.as_str() {
                "scan" => {
                    st_map.insert("files".into(), json!([]));
                }
                "clear" => {
                    self.store = None;
                    self.session_doc = None;
                    self.upload_buf = None;
                    self.sources.clear();
                    self.selection = default_selection(&json!({}));
                    st_map.insert("add_result".into(), Value::Null);
                    st_map.insert("sources".into(), json!([]));
                    st_map.insert("report".into(), Value::Null);
                    st_map.insert("selected".into(), json!(""));
                    st_map.insert("loaded".into(), json!(""));
                    payload_changed = true;
                }
                "upload" | "upload_inspect" | "upload_inspect_again" | "upload_load" => {
                    if let Some(b64_str) = req.get("b64").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                        let name = req
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("upload.json")
                            .to_string();
                        let raw = base64::engine::general_purpose::STANDARD
                            .decode(b64_str)
                            .map_err(|e| format!("Invalid base64 upload: {e}"))?;
                        self.upload_buf = Some((name, raw));
                    }
                    let (name, raw) = self
                        .upload_buf
                        .clone()
                        .ok_or_else(|| "Choose or drop a JSON file first.".to_string())?;
                    let rep = ingest::inspect_bytes(&raw, &name);
                    let sel_key = format!("upload:{name}");
                    st_map.insert("report".into(), rep.clone());
                    st_map.insert("selected".into(), json!(sel_key));
                    st_map.insert("add_result".into(), Value::Null);

                    if rep.get("ok").and_then(|v| v.as_bool()).unwrap_or(false)
                        && (action == "upload" || action == "upload_load")
                    {
                        let text = std::str::from_utf8(&raw)
                            .map(|s| s.trim_start_matches('\u{feff}'))
                            .map_err(|_| "Not UTF-8 JSON".to_string())?;
                        let doc: Value = serde_json::from_str(text).map_err(|e| format!("JSON error: {e}"))?;
                        let (store, rep2) = ingest::load_value(&doc, &name, ftg_bw, raw.len())?;
                        self.session_doc = Some(doc);
                        self.sources = vec![json!({"name": name, "size": ingest::fmt_size(raw.len()), "added": "initial file"})];
                        self.selection = default_selection(&store.payload);
                        self.store = Some(store);
                        st_map.insert("report".into(), rep2);
                        st_map.insert("loaded".into(), json!(sel_key));
                        st_map.insert("sources".into(), Value::Array(self.sources.clone()));
                        payload_changed = true;
                    }
                }
                "add" => {
                    let mut items: Vec<(String, Vec<u8>)> = Vec::new();
                    if let Some(files) = req.get("files").and_then(|v| v.as_array()) {
                        for f in files {
                            let nm = f.get("name").and_then(|v| v.as_str()).unwrap_or("upload.json").to_string();
                            let b64 = f.get("b64").and_then(|v| v.as_str()).unwrap_or("");
                            let raw = base64::engine::general_purpose::STANDARD
                                .decode(b64)
                                .map_err(|e| format!("Invalid base64: {e}"))?;
                            items.push((nm, raw));
                        }
                    }
                    if items.is_empty() {
                        return Err("Choose a JSON file to add.".into());
                    }
                    if req.get("replace").and_then(|v| v.as_bool()).unwrap_or(false) {
                        self.session_doc = None;
                        self.sources.clear();
                    }
                    let names: Vec<String> = items.iter().map(|(n, _)| n.clone()).collect();
                    for (nm, raw) in items {
                        let text = std::str::from_utf8(&raw)
                            .map(|s| s.trim_start_matches('\u{feff}'))
                            .map_err(|_| "Not UTF-8 JSON".to_string())?;
                        let doc: Value = serde_json::from_str(text).map_err(|e| format!("JSON error: {e}"))?;
                        if let Some(base_doc) = self.session_doc.clone() {
                            let mut f1 = Vec::new();
                            let mut f2 = Vec::new();
                            let base_fixed = ingest::shape_fix(&base_doc, &mut f1);
                            let new_fixed = ingest::shape_fix(&doc, &mut f2);
                            match ingest::merge_percept(&base_fixed, &new_fixed, &nm) {
                                Ok((merged, info)) => {
                                    self.session_doc = Some(merged);
                                    let summ = info.get("summary").and_then(|v| v.as_str()).unwrap_or("").to_string();
                                    self.sources.push(json!({
                                        "name": nm,
                                        "size": ingest::fmt_size(raw.len()),
                                        "added": if summ.is_empty() { "nothing new" } else { &summ },
                                    }));
                                    st_map.insert("add_result".into(), json!({
                                        "ok": true,
                                        "files": names,
                                        "summary": summ,
                                        "nothing_new": info.get("nothing_new").and_then(|v| v.as_bool()).unwrap_or(false),
                                        "duplicates": info.get("duplicates").and_then(|v| v.as_u64()).unwrap_or(0),
                                        "warnings": info.get("warnings").cloned().unwrap_or_else(|| json!([])),
                                        "message": format!("Added {}: {}", nm, if summ.is_empty() { "no new entries" } else { &summ }),
                                    }));
                                }
                                Err(conflicts) => {
                                    st_map.insert("add_result".into(), json!({
                                        "ok": false,
                                        "files": names,
                                        "conflicts": conflicts,
                                        "message": format!("{nm} was not added — it conflicts with the loaded data."),
                                    }));
                                    return Ok(());
                                }
                            }
                        } else {
                            self.session_doc = Some(doc);
                            self.sources = vec![json!({"name": nm, "size": ingest::fmt_size(raw.len()), "added": "initial file"})];
                        }
                    }
                    if let Some(doc) = self.session_doc.clone() {
                        let label = self
                            .sources
                            .first()
                            .and_then(|s| s.get("name"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("session")
                            .to_string();
                        let (mut store, rep) = ingest::load_value(&doc, &label, ftg_bw, 0)?;
                        if self.sources.len() > 1 {
                            if let Some(meta) = store.payload.get_mut("metadata").and_then(|v| v.as_object_mut()) {
                                meta.insert("merged".into(), json!(true));
                            }
                        }
                        self.selection = default_selection(&store.payload);
                        self.store = Some(store);
                        st_map.insert("report".into(), rep);
                        st_map.insert("loaded".into(), json!(format!("upload:{label}")));
                        st_map.insert("selected".into(), json!(format!("upload:{label}")));
                        st_map.insert("sources".into(), Value::Array(self.sources.clone()));
                        payload_changed = true;
                    }
                }
                other => {
                    return Err(format!("Action '{other}' requires a dropped or browsed JSON file in browser mode."));
                }
            }
            Ok(())
        })();

        if let Err(err_msg) = outcome {
            st_map.insert("error".into(), json!(err_msg));
        }
        self.input_state = Value::Object(st_map);

        json!({
            "input_state": self.input_state,
            "payload": if payload_changed {
                self.store.as_ref().map(|s| s.payload.clone()).unwrap_or_else(|| json!({}))
            } else {
                Value::Null
            },
            "selection": if payload_changed {
                self.selection.clone()
            } else {
                Value::Null
            },
        })
        .to_string()
    }
}
