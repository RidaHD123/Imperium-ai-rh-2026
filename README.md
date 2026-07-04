# IMPERIUM AI RH

A tiny (~5-10MB shell) desktop AI console that routes each query to the best
model for the job (Claude / GPT-5 / Muse), layers Tree-of-Thoughts +
self-consistency voting on top, keeps infinite local memory via SQLite +
vector search, and falls back to a fully offline 1.1B model when you have
no internet.

## Honest positioning

This app does **not** make any underlying model smarter than it already is.
What it does:

- **Routes** each request to whichever configured model tends to be strongest
  for that task category (writing → Claude, code → GPT-5, math/logic → Muse),
  based on a lightweight classifier you can retune.
- **Squeezes more reliability** out of a single call via self-consistency
  (run N times, vote) and a 3-branch Tree-of-Thoughts pass for
  logic-heavy prompts — this measurably improves *consistency*, not raw
  model capability.
- **Grounds answers** in your own documents via local RAG (SQLite +
  `sqlite-vec`), and gives models real tools (Python exec, calculator, web
  search, file read) instead of letting them guess.
- **Keeps working offline** via a lazy-downloaded 4-bit TinyLlama fallback.

We do **not** ship or claim fabricated MMLU/GSM8K/HumanEval scores. The
`benches/imperium.rs` harness is a real scaffold for you to run against your
own API keys and actual eval sets — see the caveats in that file. Any
benchmark numbers you see in this repo after you run it are only as
trustworthy as the eval harness itself; treat "beats GPT-5" claims from any
wrapper app (including this one) with skepticism until you've reproduced them.

## Install & run

```bash
# prerequisites: Rust stable, Node 20+, Tauri CLI
npm install
npm run tauri dev        # dev mode
npm run tauri build      # produces the packaged app in src-tauri/target/release/bundle
```

Set your API keys in the app's Settings panel on first launch (stored locally
in the SQLite DB, never sent anywhere but the respective provider).

## Publishing a downloadable release (GitHub)

**Do not enable GitHub Pages for this repo** — Pages serves static websites
(it looks for `index.html` at the repo root) and this is a native desktop
app; there is no website to serve. The `index.html` in `/` here is Vite's
dev-server entry point, not a deployable site.

The actual way to get a downloadable `.exe`/`.dmg`/`.AppImage` is the
`release` GitHub Actions workflow:

```bash
git tag v0.1.0
git push origin v0.1.0
```

Pushing a tag matching `v*` triggers `.github/workflows/release.yml`, which
builds the app on Windows, macOS, and Linux runners and attaches the
installers to a new (draft) GitHub Release automatically — no manual
"Create Release" click needed. Check the **Actions** tab to watch the build;
once green, find the files under **Releases** on the repo's main page.

The separate `ci.yml` workflow runs on every push/PR purely to catch build
errors early — it does not produce downloadable files.

## Architecture


```
Svelte 5 UI  ─┬─> Tauri IPC ─> Axum server (embedded, localhost only)
              │                     │
              │                     ├─ moe.rs   → task classifier + provider routing
              │                     ├─ rag.rs    → chunk/embed/retrieve (sqlite-vec)
              │                     └─ tools.rs  → sandboxed python_exec, calc, web_search, file_read
              │
              └─ lib/imperium.ts → ToT + self-consistency orchestration (client-side)
```

## What's realistic vs aspirational in the original spec

| Spec item | Status |
|---|---|
| Tauri 2 + Svelte 5 shell <5MB | Realistic, implemented |
| Rust/Axum backend, local-only server | Realistic, implemented |
| MoE-style task routing to 3 providers | Realistic, implemented |
| Self-consistency (N=5) + 3-branch ToT | Realistic, implemented client-side |
| RAG via SQLite + sqlite-vec | Realistic, implemented |
| Sandboxed python_exec / calc / web_search / file_read | Implemented with real sandboxing caveats (see `tools.rs`) |
| TinyLlama-Q4 offline fallback, lazy-loaded | Implemented as a download-on-first-offline-use path |
| ONNX bge-small-en-v1.5 embeddings bundled | Lazy-downloaded, not bundled (keeps shell <30MB) |
| "Beats GPT-5/Claude/Muse on everything, 99% auto-tune retry" | Not implemented — not a real, honest engineering claim. See harness note in `benches/imperium.rs`. |
