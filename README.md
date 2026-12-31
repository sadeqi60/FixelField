# FixelField

Local field potential analysis for deep brain stimulation. Open a Percept session report or an amplitude titration export and follow beta and entrained gamma from contact to contact. The analysis runs in Rust on your own computer, and the page opens in your browser.

FixelField is the third of three apps that share one look:

- [FixelLead](https://github.com/sadeqi60/FixeLead) for DBS lead localization
- [FixelFellow](https://github.com/sadeqi60/FixelMEG) for MEG and EEG
- FixelField for local field potentials

## Run it

### In the browser (WebAssembly / GitHub Pages)

FixelField compiles `crates/ffcore` to WebAssembly (`crates/ffwasm`) so it runs **100% in the browser** on GitHub Pages (`https://sadeqi60.github.io/FixelField/`) with zero server and zero PHI upload.

To build the browser bundle locally:

```bash
rustup target add wasm32-unknown-unknown
cargo install wasm-pack
wasm-pack build crates/ffwasm --target web --release --out-dir ../../web/pkg --no-opt
python -m http.server 8080 --directory web
```

### With the local native Rust server

```bash
cargo build --release
./target/release/ffserver serve --port 8080 --data-dir data --web-dir web
```

Then open http://127.0.0.1:8080. When `ffserver` is running, the page uses it automatically and lists every JSON recording under `data/`; otherwise it falls back to the in-browser WebAssembly engine.

To run the analysis without the page:

```bash
./target/release/ffserver analyze data/clinical1_deidentified.json
```

## The 17 views

| Group | Views | What they answer |
|---|---|---|
| Recordings | 01–04 | How beta and entrained gamma follow the stimulation, and which sensing pair carries them |
| Game theory | 05–08 | Which contact and amplitude to choose when beta, gamma and energy pull apart |
| Tail risk | 09–11 | How often bursts cross a red line, and how large the rare ones get |
| Option pricing | 12–14 | What the ability to adapt the amplitude is worth |
| Graph signal | 15–17 | Where the spectrum changes regime as the amplitude rises |

Each view is a canvas of linked figures. Click contacts on the lead to choose what they show, drag between ports to link figures, and right-click for more.

## Export

- One figure as SVG or PNG, from its own header
- The whole canvas as SVG or PNG
- Tables as CSV, computed results as JSON, references as BibTeX
- Reports as PDF: one for each analysis, or all of them in one file with a cover, contents and bookmarks
- A report bundle as ZIP: every report, each figure as SVG and 300 dpi PNG, each table as CSV, the results and the references

Open **Reports** in the header to look at the pages first. A case label can be put on every page, and the file name stays out unless you turn it on. Reports are made in the browser and use the default settings of each analysis. The command line still writes the older HTML report.

Exported figures are drawn on white, also when the app is dark. In the local app, tables and results exported from the menu are saved in `reports/` too. Exported files carry details from the recording, so check them before sharing.

## Folders

```
data/              recordings
crates/ffcore/     analysis engine
crates/ffserver/   local server and command line
web/               the page: index.html, css, js, fonts
reports/           exported files
backup/            the app as it was before the redesign
```

| `crates/ffcore/src` | What it does |
|---|---|
| `ingest.rs` | Detects, checks and repairs files, and merges several sessions of one patient |
| `parser.rs` | Leads, therapy groups, impedances, survey spectra, Welch PSD, STFT, beta and FTG, phase, chronic trends |
| `game.rs` | Bandits, minimax, Nash, Nash bargaining, Stackelberg, dose-response fits with bootstrap intervals |
| `risk.rs` | Envelopes, VaR and CVaR, POT/GPD, Poisson breach rate, GEV block maxima, Kupiec backtest |
| `options.rs` | Log-OU fits, Black-76, Nelson–Ramaswamy tree, implied-volatility smile |
| `weave.rs` | Similarity graph, Laplacians, Fiedler value, GTV, LGFE, GSE, phase clock, Takens embedding |
| `citations.rs` | The references behind each method |
| `report.rs` | HTML report, CSV, JSON, BibTeX, ZIP |

| `web` | What it does |
|---|---|
| `js/brand.js` | The logo, drawn from numbers. `favicon.svg` and `crates/ffcore/assets/lockup.svg` come from it |
| `js/studio.js` | Rail, canvas and all figures |
| `js/app.js` | Header, dialogs and the link to the server |
| `css/app.css` | Colours, type, header and dialogs |
| `css/studio.css` | Rail, canvas, figure cards and start page |
| `js/report/` | The PDF reports: page layout, figures, the text of each report, and the PDF and ZIP writers |

Formulas are typeset by KaTeX, loaded from jsDelivr. Without a connection they appear as plain text and everything else still works.

FixelField is a research tool. Read its results alongside the clinical examination and approved programming procedures.
