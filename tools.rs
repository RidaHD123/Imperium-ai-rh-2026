// tools.rs — real tool implementations, with honest sandboxing caveats.
//
// IMPORTANT: "sandboxed" python_exec here means resource-limited and
// timeout-bounded subprocess execution, NOT a hardened security boundary.
// A subprocess with `python3` on PATH can still touch the filesystem within
// its permissions and make network calls unless you additionally run it in
// a container/VM/gVisor/Firecracker jail. For a real production shipped app,
// wire `run_python_sandboxed` to a WASM Python runtime (e.g. Pyodide via
// wasmtime) or a disposable container instead of a bare subprocess — the
// subprocess version below is a correct starting point for local
// single-user use, not a boundary you should trust against untrusted input.

use std::process::Stdio;
use std::time::Duration;
use thiserror::Error;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::time::timeout;

#[derive(Debug, Error)]
pub enum ToolError {
    #[error("execution timed out after {0:?}")]
    Timeout(Duration),
    #[error("process failed: {0}")]
    ProcessError(String),
    #[error("unsupported language/tool: {0}")]
    Unsupported(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("calc error: {0}")]
    Calc(String),
}

const EXEC_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_OUTPUT_BYTES: usize = 100_000;

/// Runs Python in a resource-limited subprocess. Network access should be
/// disabled at the OS/container level for true sandboxing (see module docs).
pub async fn run_python_sandboxed(code: &str) -> Result<String, ToolError> {
    // Reject anything trying to obviously break out or do dangerous I/O.
    // This is a denylist, not a real security control — pair it with actual
    // process isolation before exposing this to untrusted input.
    let banned = ["os.system", "subprocess", "socket", "__import__('os')", "eval(", "exec("];
    for b in banned {
        if code.contains(b) {
            return Err(ToolError::ProcessError(format!(
                "blocked potentially unsafe call: {b}"
            )));
        }
    }

    let mut child = Command::new("python3")
        .arg("-I") // isolated mode: ignore PYTHONPATH/site customizations
        .arg("-c")
        .arg(code)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    let output = timeout(EXEC_TIMEOUT, child.wait_with_output())
        .await
        .map_err(|_| ToolError::Timeout(EXEC_TIMEOUT))??;

    let mut stdout = String::from_utf8_lossy(&output.stdout).to_string();
    stdout.truncate(MAX_OUTPUT_BYTES);

    if !output.status.success() {
        let mut stderr = String::from_utf8_lossy(&output.stderr).to_string();
        stderr.truncate(MAX_OUTPUT_BYTES);
        return Err(ToolError::ProcessError(stderr));
    }

    Ok(stdout)
}

/// Deterministic arithmetic/algebra without shelling out — safe by
/// construction since it never evaluates arbitrary code. Uses the `meval`
/// crate-style approach: a small recursive-descent expression parser.
pub fn run_calc(expr: &str) -> Result<String, ToolError> {
    let mut parser = CalcParser::new(expr);
    let result = parser.parse_expr().map_err(ToolError::Calc)?;
    if !parser.at_end() {
        return Err(ToolError::Calc(format!(
            "unexpected trailing input at position {}",
            parser.pos
        )));
    }
    Ok(result.to_string())
}

pub async fn read_file_sandboxed(path: &str, allowed_root: &std::path::Path) -> Result<String, ToolError> {
    let requested = std::path::Path::new(path);
    let canonical = tokio::fs::canonicalize(requested).await?;
    let allowed_canonical = tokio::fs::canonicalize(allowed_root).await?;

    if !canonical.starts_with(&allowed_canonical) {
        return Err(ToolError::ProcessError(
            "file access denied: outside allowed workspace".into(),
        ));
    }

    let mut content = tokio::fs::read_to_string(canonical).await?;
    content.truncate(MAX_OUTPUT_BYTES);
    Ok(content)
}

/// Web search hook. Delegates to a real search API (Brave/SerpAPI/Bing) —
/// plug in your provider of choice; left as an explicit env-var-gated call
/// rather than a fake stub that returns made-up results.
pub async fn web_search(http: &reqwest::Client, query: &str) -> Result<String, ToolError> {
    let api_key = std::env::var("SEARCH_API_KEY")
        .map_err(|_| ToolError::ProcessError("SEARCH_API_KEY not set".into()))?;

    let resp = http
        .get("https://api.search.brave.com/res/v1/web/search")
        .header("X-Subscription-Token", api_key)
        .query(&[("q", query)])
        .send()
        .await
        .map_err(|e| ToolError::ProcessError(e.to_string()))?;

    let body: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| ToolError::ProcessError(e.to_string()))?;

    Ok(body.to_string())
}

// --- minimal recursive-descent calculator: + - * / ^ ( ) and decimals ---

struct CalcParser<'a> {
    input: &'a [u8],
    pos: usize,
}

impl<'a> CalcParser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            input: input.as_bytes(),
            pos: 0,
        }
    }

    fn at_end(&mut self) -> bool {
        self.skip_ws();
        self.pos >= self.input.len()
    }

    fn skip_ws(&mut self) {
        while self.pos < self.input.len() && self.input[self.pos] == b' ' {
            self.pos += 1;
        }
    }

    fn parse_expr(&mut self) -> Result<f64, String> {
        let mut value = self.parse_term()?;
        loop {
            self.skip_ws();
            match self.peek() {
                Some(b'+') => {
                    self.pos += 1;
                    value += self.parse_term()?;
                }
                Some(b'-') => {
                    self.pos += 1;
                    value -= self.parse_term()?;
                }
                _ => break,
            }
        }
        Ok(value)
    }

    fn parse_term(&mut self) -> Result<f64, String> {
        let mut value = self.parse_factor()?;
        loop {
            self.skip_ws();
            match self.peek() {
                Some(b'*') => {
                    self.pos += 1;
                    value *= self.parse_factor()?;
                }
                Some(b'/') => {
                    self.pos += 1;
                    let rhs = self.parse_factor()?;
                    if rhs == 0.0 {
                        return Err("division by zero".into());
                    }
                    value /= rhs;
                }
                Some(b'^') => {
                    self.pos += 1;
                    value = value.powf(self.parse_factor()?);
                }
                _ => break,
            }
        }
        Ok(value)
    }

    fn parse_factor(&mut self) -> Result<f64, String> {
        self.skip_ws();
        match self.peek() {
            Some(b'-') => {
                self.pos += 1;
                Ok(-self.parse_factor()?)
            }
            Some(b'(') => {
                self.pos += 1;
                let v = self.parse_expr()?;
                self.skip_ws();
                if self.peek() != Some(b')') {
                    return Err("expected closing parenthesis".into());
                }
                self.pos += 1;
                Ok(v)
            }
            Some(c) if c.is_ascii_digit() || c == b'.' => self.parse_number(),
            other => Err(format!("unexpected token: {:?}", other)),
        }
    }

    fn parse_number(&mut self) -> Result<f64, String> {
        let start = self.pos;
        while self.pos < self.input.len()
            && (self.input[self.pos].is_ascii_digit() || self.input[self.pos] == b'.')
        {
            self.pos += 1;
        }
        std::str::from_utf8(&self.input[start..self.pos])
            .map_err(|e| e.to_string())?
            .parse::<f64>()
            .map_err(|e| e.to_string())
    }

    fn peek(&self) -> Option<u8> {
        self.input.get(self.pos).copied()
    }
}
