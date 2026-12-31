use axum::{
    extract::{DefaultBodyLimit, State},
    http::{header, StatusCode},
    response::{Html, IntoResponse},
    routing::{get, post},
    Json, Router,
};
use base64::Engine;
use clap::{Parser, Subcommand};
use ffcore::{citations, default_selection, ingest, report, FullStore};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tower_http::cors::CorsLayer;
use tower_http::services::ServeDir;

#[derive(Parser)]
#[command(name = "ffserver", about = "FixelField — Rust DBS LFP programming studio server & CLI")]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Start the FixelField HTTP web server
    Serve {
        #[arg(long, default_value_t = 8080)]
        port: u16,
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value = ".")]
        data_dir: PathBuf,
        #[arg(long, default_value = "web")]
        web_dir: PathBuf,
        #[arg(long, default_value = "reports")]
        report_dir: PathBuf,
    },
    /// Run the full Rust analytical pipeline on a JSON file and print summary
    Analyze {
        /// Path to Percept or titration JSON file
        input: PathBuf,
        /// Optional output path to write the full payload JSON
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

struct SessionState {
    data_dir: PathBuf,
    report_dir: PathBuf,
    store: Option<FullStore>,
    session_doc: Option<Value>,
    sources: Vec<Value>,
    upload_buf: Option<(String, Vec<u8>)>,
    input_state: Value,
    selection: Value,
}

type SharedState = Arc<Mutex<SessionState>>;

fn capabilities_json() -> Value {
    json!({
        "wasm": false,
        "rust_backend": true,
        "typst": false,
        "docx": false,
        "html": true,
        "zip": true,
        "csv": true,
        "json": true,
        "svg": true,
    })
}

async fn api_health(State(state): State<SharedState>) -> impl IntoResponse {
    let st = state.lock().unwrap();
    let files = ingest::scan_folder(&st.data_dir, 400);
    Json(json!({
        "ok": true,
        "app": "FixelField",
        "version": env!("CARGO_PKG_VERSION"),
        "backend": "Rust (ffcore)",
        "data_dir": st.data_dir.to_string_lossy(),
        "files_count": files.len(),
        "has_loaded_session": st.store.is_some(),
        "capabilities": capabilities_json(),
    }))
}

async fn api_state(State(state): State<SharedState>) -> impl IntoResponse {
    let st = state.lock().unwrap();
    Json(json!({
        "input_state": st.input_state,
        "capabilities": capabilities_json(),
        "selection": st.selection,
        "payload": st.store.as_ref().map(|s| s.payload.clone()).unwrap_or_else(|| json!({})),
    }))
}

async fn api_input(State(state): State<SharedState>, Json(req): Json<Value>) -> impl IntoResponse {
    let t0 = Instant::now();
    let rid = req.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let action = req.get("action").and_then(|v| v.as_str()).unwrap_or("").to_string();

    // Run potentially heavy DSP parsing on a blocking thread so tokio stays responsive.
    let rid_c = rid.clone();
    let action_c = action.clone();
    let state_clone = Arc::clone(&state);
    let res = tokio::task::spawn_blocking(move || handle_input_sync(&state_clone, &req, &rid_c, &action_c, t0))
        .await
        .unwrap_or_else(|e| {
            json!({
                "input_state": { "id": rid, "action": action, "error": format!("Worker error: {e}") },
                "payload": null,
                "selection": null,
            })
        });

    (StatusCode::OK, Json(res))
}

fn handle_input_sync(
    state: &SharedState,
    req: &Value,
    rid: &str,
    action: &str,
    t0: Instant,
) -> Value {
    let mut guard = state.lock().unwrap();
    let mut st_map = guard
        .input_state
        .as_object()
        .cloned()
        .unwrap_or_default();
    st_map.insert("id".into(), json!(rid));
    st_map.insert("action".into(), json!(action));
    st_map.insert("error".into(), json!(""));

    let mut payload_changed = false;
    let ftg_bw = guard
        .selection
        .get("ftg_half_bw_hz")
        .and_then(|v| v.as_f64())
        .unwrap_or(4.0);

    let outcome: Result<(), String> = (|| {
        match action {
            "scan" => {
                if let Some(dir) = req.get("data_dir").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                    guard.data_dir = PathBuf::from(dir);
                }
                let files = ingest::scan_folder(&guard.data_dir, 400);
                st_map.insert("data_dir".into(), json!(guard.data_dir.to_string_lossy()));
                st_map.insert("files".into(), Value::Array(files));
            }
            "clear" => {
                guard.store = None;
                guard.session_doc = None;
                guard.upload_buf = None;
                guard.sources.clear();
                guard.selection = default_selection(&json!({}));
                st_map.insert("add_result".into(), Value::Null);
                st_map.insert("sources".into(), json!([]));
                st_map.insert("report".into(), Value::Null);
                st_map.insert("selected".into(), json!(""));
                st_map.insert("loaded".into(), json!(""));
                payload_changed = true;
            }
            "inspect" | "load" | "inspect_load" => {
                let src = req.get("path").and_then(|v| v.as_str()).unwrap_or("");
                if src.is_empty() {
                    return Err("Choose a JSON file first.".into());
                }
                let p = resolve_path(&guard.data_dir, src);
                let rep = ingest::inspect_path(&p);
                st_map.insert("report".into(), rep.clone());
                st_map.insert("selected".into(), json!(src));
                st_map.insert("add_result".into(), Value::Null);
                if rep.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) && action != "inspect" {
                    let raw = std::fs::read(&p).map_err(|e| format!("Read error: {e}"))?;
                    let doc: Value = serde_json::from_slice(&raw).map_err(|e| format!("JSON error: {e}"))?;
                    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or(src);
                    let (store, rep2) = ingest::load_value(&doc, name, ftg_bw, raw.len())?;
                    guard.session_doc = Some(doc);
                    guard.sources = vec![json!({"name": name, "size": ingest::fmt_size(raw.len()), "added": "initial file"})];
                    guard.selection = default_selection(&store.payload);
                    guard.store = Some(store);
                    st_map.insert("report".into(), rep2);
                    st_map.insert("loaded".into(), json!(src));
                    st_map.insert("sources".into(), Value::Array(guard.sources.clone()));
                    payload_changed = true;
                }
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
                    guard.upload_buf = Some((name, raw));
                }
                let (name, raw) = guard
                    .upload_buf
                    .clone()
                    .ok_or_else(|| "Upload the file again.".to_string())?;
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
                    guard.session_doc = Some(doc);
                    guard.sources = vec![json!({"name": name, "size": ingest::fmt_size(raw.len()), "added": "initial file"})];
                    guard.selection = default_selection(&store.payload);
                    guard.store = Some(store);
                    st_map.insert("report".into(), rep2);
                    st_map.insert("loaded".into(), json!(sel_key));
                    st_map.insert("sources".into(), Value::Array(guard.sources.clone()));
                    payload_changed = true;
                }
            }
            "add" => {
                let mut items: Vec<(String, Vec<u8>)> = Vec::new();
                if let Some(p_str) = req.get("path").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                    for part in p_str.split('|') {
                        let p = resolve_path(&guard.data_dir, part);
                        let raw = std::fs::read(&p).map_err(|e| format!("Read error: {e}"))?;
                        let nm = p.file_name().and_then(|n| n.to_str()).unwrap_or(part).to_string();
                        items.push((nm, raw));
                    }
                }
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
                    guard.session_doc = None;
                    guard.sources.clear();
                }

                let names: Vec<String> = items.iter().map(|(n, _)| n.clone()).collect();
                for (nm, raw) in items {
                    let text = std::str::from_utf8(&raw)
                        .map(|s| s.trim_start_matches('\u{feff}'))
                        .map_err(|_| "Not UTF-8 JSON".to_string())?;
                    let doc: Value = serde_json::from_str(text).map_err(|e| format!("JSON error: {e}"))?;
                    if let Some(base_doc) = guard.session_doc.clone() {
                        let mut f1 = Vec::new();
                        let mut f2 = Vec::new();
                        let base_fixed = ingest::shape_fix(&base_doc, &mut f1);
                        let new_fixed = ingest::shape_fix(&doc, &mut f2);
                        match ingest::merge_percept(&base_fixed, &new_fixed, &nm) {
                            Ok((merged, info)) => {
                                guard.session_doc = Some(merged);
                                let summ = info.get("summary").and_then(|v| v.as_str()).unwrap_or("").to_string();
                                guard.sources.push(json!({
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
                        guard.session_doc = Some(doc);
                        guard.sources = vec![json!({"name": nm, "size": ingest::fmt_size(raw.len()), "added": "initial file"})];
                    }
                }

                if let Some(doc) = guard.session_doc.clone() {
                    let label = guard
                        .sources
                        .first()
                        .and_then(|s| s.get("name"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("session")
                        .to_string();
                    let (mut store, rep) = ingest::load_value(&doc, &label, ftg_bw, 0)?;
                    if guard.sources.len() > 1 {
                        if let Some(meta) = store.payload.get_mut("metadata").and_then(|v| v.as_object_mut()) {
                            meta.insert("merged".into(), json!(true));
                        }
                    }
                    guard.selection = default_selection(&store.payload);
                    guard.store = Some(store);
                    st_map.insert("report".into(), rep);
                    st_map.insert("loaded".into(), json!(format!("upload:{label}")));
                    st_map.insert("selected".into(), json!(format!("upload:{label}")));
                    st_map.insert("sources".into(), Value::Array(guard.sources.clone()));
                    payload_changed = true;
                }
            }
            other => {
                return Err(format!("Unknown input action '{other}'"));
            }
        }
        Ok(())
    })();

    if let Err(err_msg) = outcome {
        st_map.insert("error".into(), json!(err_msg));
    }
    st_map.insert(
        "elapsed_s".into(),
        json!((t0.elapsed().as_secs_f64() * 100.0).round() / 100.0),
    );
    guard.input_state = Value::Object(st_map);

    json!({
        "input_state": guard.input_state,
        "payload": if payload_changed {
            guard.store.as_ref().map(|s| s.payload.clone()).unwrap_or_else(|| json!({}))
        } else {
            Value::Null
        },
        "selection": if payload_changed {
            guard.selection.clone()
        } else {
            Value::Null
        },
    })
}

fn resolve_path(data_dir: &Path, src: &str) -> PathBuf {
    let p = PathBuf::from(src);
    if p.exists() {
        p
    } else {
        data_dir.join(src)
    }
}

async fn api_export(State(state): State<SharedState>, Json(req): Json<Value>) -> impl IntoResponse {
    let (payload, report_dir) = {
        let st = state.lock().unwrap();
        let p = st
            .store
            .as_ref()
            .map(|s| s.payload.clone())
            .unwrap_or_else(|| json!({}));
        (p, st.report_dir.clone())
    };
    let res = tokio::task::spawn_blocking(move || report::build_export(&payload, &req, &report_dir))
        .await
        .unwrap_or_else(|e| json!({"ok": false, "error": format!("Export worker failed: {e}")}));
    (StatusCode::OK, Json(res))
}

async fn api_references() -> impl IntoResponse {
    Json(citations::references_json())
}

async fn api_report_html(State(state): State<SharedState>) -> impl IntoResponse {
    let payload = {
        let st = state.lock().unwrap();
        st.store
            .as_ref()
            .map(|s| s.payload.clone())
            .unwrap_or_else(|| json!({}))
    };
    let html = tokio::task::spawn_blocking(move || report::build_html_report(&payload, &json!({})))
        .await
        .unwrap_or_else(|e| format!("<h1>Report generation error</h1><p>{e}</p>"));
    ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], Html(html))
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    match cli.command {
        Some(Commands::Analyze { input, out }) => {
            let t0 = Instant::now();
            match ingest::load_path(&input, 4.0) {
                Ok((store, rep)) => {
                    let dt = t0.elapsed().as_secs_f64();
                    let p = &store.payload;
                    let n_recs = p.get("recordings").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
                    let n_mont = p.get("montage").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
                    let n_grp = p.get("groups").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
                    let gt_l = p.pointer("/game_theory/hemispheres/Left/arms").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
                    let gt_r = p.pointer("/game_theory/hemispheres/Right/arms").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
                    let rk_l = p.pointer("/risk/hemispheres/Left/series").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
                    let rk_r = p.pointer("/risk/hemispheres/Right/series").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
                    let op_l = p.pointer("/options/hemispheres/Left/series").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
                    let op_r = p.pointer("/options/hemispheres/Right/series").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
                    let wv_l = p.pointer("/weave/hemispheres/Left/series").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
                    let wv_r = p.pointer("/weave/hemispheres/Right/series").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);

                    println!("FixelField Rust Pipeline OK in {:.3} s", dt);
                    println!("  Summary: {}", rep.get("summary").and_then(|v| v.as_str()).unwrap_or(""));
                    println!("  Recordings: {n_recs} | Montage: {n_mont} | Groups: {n_grp}");
                    println!("  GameTheory arms: L={gt_l}, R={gt_r}");
                    println!("  Risk series:     L={rk_l}, R={rk_r}");
                    println!("  Options series:  L={op_l}, R={op_r}");
                    println!("  GSP/Weave:       L={wv_l}, R={wv_r}");

                    if let Some(out_path) = out {
                        let s = serde_json::to_string_pretty(&store.payload).unwrap();
                        std::fs::write(&out_path, s).expect("Failed to write output JSON");
                        println!("  Wrote payload to {}", out_path.display());
                    }
                }
                Err(e) => {
                    eprintln!("Error: {e}");
                    std::process::exit(1);
                }
            }
        }
        Some(Commands::Serve {
            port,
            host,
            data_dir,
            web_dir,
            report_dir,
        }) => {
            run_server(&host, port, data_dir, web_dir, report_dir).await;
        }
        None => {
            run_server(
                "127.0.0.1",
                8080,
                PathBuf::from("."),
                PathBuf::from("web"),
                PathBuf::from("reports"),
            )
            .await;
        }
    }
}

async fn run_server(host: &str, port: u16, data_dir: PathBuf, web_dir: PathBuf, report_dir: PathBuf) {
    let files = ingest::scan_folder(&data_dir, 400);
    let initial_input_state = json!({
        "data_dir": data_dir.to_string_lossy(),
        "files": files,
        "loaded": "",
        "report": Value::Null,
        "modality": "lfp",
    });

    let shared = Arc::new(Mutex::new(SessionState {
        data_dir: data_dir.clone(),
        report_dir,
        store: None,
        session_doc: None,
        sources: Vec::new(),
        upload_buf: None,
        input_state: initial_input_state,
        selection: default_selection(&json!({})),
    }));

    let app = Router::new()
        .route("/api/health", get(api_health))
        .route("/api/state", get(api_state))
        .route("/api/references", get(api_references))
        .route("/api/report/html", get(api_report_html))
        .route("/api/input", post(api_input))
        .route("/api/export", post(api_export))
        .nest_service("/", ServeDir::new(&web_dir))
        .layer(DefaultBodyLimit::max(128 * 1024 * 1024))
        .layer(CorsLayer::permissive())
        .with_state(shared);

    let addr: SocketAddr = format!("{host}:{port}").parse().expect("Invalid host:port");
    println!("FixelField Rust server listening on http://{addr}");
    println!("  Web root:  {}", web_dir.display());
    println!("  Data dir:  {}", data_dir.display());

    let listener = tokio::net::TcpListener::bind(addr).await.expect("Failed to bind port");
    axum::serve(listener, app).await.expect("Server error");
}
