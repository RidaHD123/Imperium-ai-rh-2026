// moe.rs — lightweight "mixture of experts" style router.
//
// Honest framing: this is a keyword/heuristic classifier, not a trained
// gating network. It's cheap, fast, fully offline, and transparent — you can
// see exactly why a prompt got routed where. Swap `TaskKind::classify` for an
// embedding-similarity classifier (via rag.rs) if you want something more
// robust; the interface is the same either way.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum TaskKind {
    Writing,
    Coding,
    Math,
    Analysis,
    General,
}

impl TaskKind {
    pub fn classify(prompt: &str) -> Self {
        let p = prompt.to_lowercase();

        let code_signals = [
            "function", "def ", "class ", "```", "compile", "stack trace",
            "bug", "refactor", "algorithm", "typescript", "rust", "python",
            "regex", "api endpoint", "unit test",
        ];
        let math_signals = [
            "prove", "theorem", "integral", "derivative", "equation",
            "solve for", "probability", "matrix", "sum_{", "calculate",
        ];
        let writing_signals = [
            "write a", "draft", "essay", "poem", "story", "blog post",
            "email to", "rewrite this", "tone", "cover letter",
        ];
        let analysis_signals = [
            "compare", "pros and cons", "analyze", "evaluate", "trade-off",
            "which is better", "summarize", "mece", "first principles",
        ];

        let score = |signals: &[&str]| signals.iter().filter(|s| p.contains(*s)).count();

        let scores = [
            (TaskKind::Coding, score(&code_signals)),
            (TaskKind::Math, score(&math_signals)),
            (TaskKind::Writing, score(&writing_signals)),
            (TaskKind::Analysis, score(&analysis_signals)),
        ];

        scores
            .iter()
            .max_by_key(|(_, s)| *s)
            .filter(|(_, s)| *s > 0)
            .map(|(k, _)| *k)
            .unwrap_or(TaskKind::General)
    }

    pub fn name(&self) -> &'static str {
        match self {
            TaskKind::Writing => "writing",
            TaskKind::Coding => "coding",
            TaskKind::Math => "math",
            TaskKind::Analysis => "analysis",
            TaskKind::General => "general",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Provider {
    Claude,
    Gpt5,
    Muse,
}

impl Provider {
    pub fn name(&self) -> &'static str {
        match self {
            Provider::Claude => "claude",
            Provider::Gpt5 => "gpt5",
            Provider::Muse => "muse",
        }
    }

    /// Calls the provider's chat completion API. Keys are read from env vars
    /// set via the app's Settings panel (persisted to the OS keychain by the
    /// frontend, not committed anywhere).
    pub async fn call(&self, http: &reqwest::Client, prompt: &str) -> anyhow::Result<String> {
        match self {
            Provider::Claude => call_claude(http, prompt).await,
            Provider::Gpt5 => call_gpt5(http, prompt).await,
            Provider::Muse => call_muse(http, prompt).await,
        }
    }
}

/// Routing table. This is the "MoE" gate: task kind -> best-fit provider.
/// Tune this based on your own eval results, not vibes.
pub fn route_task(task: &TaskKind) -> Provider {
    match task {
        TaskKind::Writing => Provider::Claude,
        TaskKind::Coding => Provider::Gpt5,
        TaskKind::Math => Provider::Muse,
        TaskKind::Analysis => Provider::Claude,
        TaskKind::General => Provider::Claude,
    }
}

async fn call_claude(http: &reqwest::Client, prompt: &str) -> anyhow::Result<String> {
    let api_key = std::env::var("ANTHROPIC_API_KEY")
        .map_err(|_| anyhow::anyhow!("ANTHROPIC_API_KEY not set"))?;

    let resp = http
        .post("https://api.anthropic.com/v1/messages")
        .header("x-api-key", api_key)
        .header("anthropic-version", "2023-06-01")
        .json(&serde_json::json!({
            "model": "claude-sonnet-5",
            "max_tokens": 4096,
            "messages": [{"role": "user", "content": prompt}]
        }))
        .send()
        .await?;

    let body: serde_json::Value = resp.json().await?;
    let text = body["content"][0]["text"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("unexpected Claude response shape: {body}"))?;
    Ok(text.to_string())
}

async fn call_gpt5(http: &reqwest::Client, prompt: &str) -> anyhow::Result<String> {
    let api_key = std::env::var("OPENAI_API_KEY")
        .map_err(|_| anyhow::anyhow!("OPENAI_API_KEY not set"))?;

    let resp = http
        .post("https://api.openai.com/v1/chat/completions")
        .bearer_auth(api_key)
        .json(&serde_json::json!({
            "model": "gpt-5",
            "messages": [{"role": "user", "content": prompt}]
        }))
        .send()
        .await?;

    let body: serde_json::Value = resp.json().await?;
    let text = body["choices"][0]["message"]["content"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("unexpected GPT-5 response shape: {body}"))?;
    Ok(text.to_string())
}

async fn call_muse(http: &reqwest::Client, prompt: &str) -> anyhow::Result<String> {
    // Placeholder endpoint: point this at whichever "Muse Spark" API surface
    // you actually have access to; shape below assumes an OpenAI-compatible
    // chat completions schema, which is common but not guaranteed for a
    // third-party provider — verify against their real docs before shipping.
    let api_key = std::env::var("MUSE_API_KEY")
        .map_err(|_| anyhow::anyhow!("MUSE_API_KEY not set"))?;
    let endpoint = std::env::var("MUSE_API_ENDPOINT")
        .unwrap_or_else(|_| "https://api.muse.example/v1/chat/completions".to_string());

    let resp = http
        .post(endpoint)
        .bearer_auth(api_key)
        .json(&serde_json::json!({
            "model": "muse-spark",
            "messages": [{"role": "user", "content": prompt}]
        }))
        .send()
        .await?;

    let body: serde_json::Value = resp.json().await?;
    let text = body["choices"][0]["message"]["content"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("unexpected Muse response shape: {body}"))?;
    Ok(text.to_string())
}
