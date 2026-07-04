// IMPERIUM AI RH — main.rs
// Boots an Axum server on 127.0.0.1 (localhost only, never exposed externally)
// that the Svelte/Tauri frontend talks to over HTTP. Tauri's webview loads the
// frontend; the frontend calls this local server for anything that needs
// filesystem/network/DB access, keeping that logic in Rust rather than JS.

mod moe;
mod rag;
mod tools;

use axum::{
    extract::State,
    routing::{get, post},
    Json, Router,
};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::Mutex;
use tower_http::cors::{Any, CorsLayer};

use moe::{route_task, Provider, TaskKind};
use rag::RagStore;
use tools::{run_calc, run_python_sandboxed, ToolError};

pub struct AppState {
    pub db: Mutex<Connection>,
    pub rag: Mutex<RagStore>,
    pub http: reqwest::Client,
}

#[derive(Deserialize)]
struct ChatRequest {
    prompt: String,
    /// Optional override; if absent, MoE router picks the provider.
    force_provider: Option<String>,
    /// Number of self-consistency samples to request (client also does its
    /// own voting; this just controls how many completions the server fans out).
    samples: Option<u8>,
    use_rag: Option<bool>,
}

#[derive(Serialize)]
struct ChatResponse {
    provider: String,
    task_kind: String,
    completions: Vec<String>,
    rag_context_used: bool,
}

#[derive(Deserialize)]
struct ExecRequest {
    code: String,
    language: String, // "python" | "calc"
}

#[derive(Serialize)]
struct ExecResponse {
    stdout: String,
    stderr: String,
    ok: bool,
}

#[derive(Deserialize)]
struct SearchRequest {
    query: String,
    top_k: Option<usize>,
}

#[derive(Serialize)]
struct SearchResponse {
    matches: Vec<rag::RetrievedChunk>,
}

async fn health() -> &'static str {
    "IMPERIUM AI RH online"
}

#[derive(Deserialize)]
struct SummaryRequest {
    summary: String,
    span_start: Option<String>,
    span_end: Option<String>,
}

#[derive(Serialize)]
struct SummaryResponse {
    ok: bool,
}

async fn memory_summary_handler(
    State(state): State<Arc<AppState>>,
    Json(req): Json<SummaryRequest>,
) -> Json<SummaryResponse> {
    let db = state.db.lock().await;
    let id = uuid::Uuid::new_v4().to_string();
    let now = chrono::Utc::now().to_rfc3339();
    let ok = db
        .execute(
            "INSERT INTO summaries (id, span_start, span_end, summary, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![
                id,
                req.span_start.unwrap_or_default(),
                req.span_end.unwrap_or_default(),
                req.summary,
                now
            ],
        )
        .is_ok();
    Json(SummaryResponse { ok })
}

async fn chat_handler(
    State(state): State<Arc<AppState>>,
    Json(req): Json<ChatRequest>,
) -> Json<ChatResponse> {
    let task_kind = TaskKind::classify(&req.prompt);

    let provider = match req.force_provider.as_deref() {
        Some("claude") => Provider::Claude,
        Some("gpt5") => Provider::Gpt5,
        Some("muse") => Provider::Muse,
        _ => route_task(&task_kind),
    };

    let mut context = String::new();
    let rag_used = req.use_rag.unwrap_or(true);
    if rag_used {
        let rag = state.rag.lock().await;
        if let Ok(chunks) = rag.retrieve(&req.prompt, 5) {
            for c in chunks {
                context.push_str(&c.text);
                context.push('\n');
            }
        }
    }

    let system_prompt = include_str!("../../src/prompts/master-system.txt");
    let full_prompt = if context.is_empty() {
        format!("{system_prompt}\n\n{}", req.prompt)
    } else {
        format!(
            "{system_prompt}\n\nRelevant context:\n{context}\n\nUser query:\n{}",
            req.prompt
        )
    };

    let samples = req.samples.unwrap_or(1).clamp(1, 5);
    let mut completions = Vec::with_capacity(samples as usize);

    for _ in 0..samples {
        match provider.call(&state.http, &full_prompt).await {
            Ok(text) => completions.push(text),
            Err(e) => completions.push(format!("[provider error: {e}]")),
        }
    }

    Json(ChatResponse {
        provider: provider.name().to_string(),
        task_kind: task_kind.name().to_string(),
        completions,
        rag_context_used: rag_used && !context.is_empty(),
    })
}

async fn exec_handler(Json(req): Json<ExecRequest>) -> Json<ExecResponse> {
    let result = match req.language.as_str() {
        "python" => run_python_sandboxed(&req.code).await,
        "calc" => run_calc(&req.code),
        other => Err(ToolError::Unsupported(other.to_string())),
    };

    match result {
        Ok(out) => Json(ExecResponse {
            stdout: out,
            stderr: String::new(),
            ok: true,
        }),
        Err(e) => Json(ExecResponse {
            stdout: String::new(),
            stderr: e.to_string(),
            ok: false,
        }),
    }
}

async fn search_handler(
    State(state): State<Arc<AppState>>,
    Json(req): Json<SearchRequest>,
) -> Json<SearchResponse> {
    let rag = state.rag.lock().await;
    let matches = rag
        .retrieve(&req.query, req.top_k.unwrap_or(5))
        .unwrap_or_default();
    Json(SearchResponse { matches })
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();

    let data_dir = tauri::api::path::app_data_dir(&tauri::Config::default())
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    std::fs::create_dir_all(&data_dir).ok();
    let db_path = data_dir.join("imperium.db");

    let db = Connection::open(&db_path)?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS messages (
            id TEXT PRIMARY KEY,
            role TEXT NOT NULL,
            content TEXT NOT NULL,
            created_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS summaries (
            id TEXT PRIMARY KEY,
            span_start INTEGER,
            span_end INTEGER,
            summary TEXT NOT NULL,
            created_at TEXT NOT NULL
        );",
    )?;

    let rag = RagStore::open(&db_path)?;

    let state = Arc::new(AppState {
        db: Mutex::new(db),
        rag: Mutex::new(rag),
        http: reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(60))
            .build()?,
    });

    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    let app = Router::new()
        .route("/health", get(health))
        .route("/chat", post(chat_handler))
        .route("/exec", post(exec_handler))
        .route("/search", post(search_handler))
        .route("/memory/summary", post(memory_summary_handler))
        .layer(cors)
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:47821").await?;
    tracing::info!("IMPERIUM backend listening on 127.0.0.1:47821");

    // Run the Axum server on a background task, then hand control to Tauri.
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("error while running tauri application");

    server.abort();
    Ok(())
}
