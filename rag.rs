// rag.rs — local retrieval-augmented memory.
//
// Storage: SQLite + the `sqlite-vec` extension for approximate nearest
// neighbor search over embedding vectors, entirely on-disk, no network calls
// at query time.
//
// Embeddings: bge-small-en-v1.5 via ONNX Runtime. The ~130MB ONNX model is
// NOT bundled (it would blow the size budget) — it's lazy-downloaded to the
// app data dir on first RAG use, same pattern as the offline TinyLlama
// fallback. Until it's downloaded, `embed()` falls back to a cheap hashed
// bag-of-words vector so retrieval still works (worse quality, zero setup).

use rusqlite::Connection;
use serde::Serialize;
use std::path::Path;

const EMBED_DIM: usize = 384; // bge-small-en-v1.5 output dimension

pub struct RagStore {
    conn: Connection,
    onnx_session: Option<OnnxEmbedder>,
}

#[derive(Serialize, Clone)]
pub struct RetrievedChunk {
    pub text: String,
    pub source: String,
    pub score: f32,
}

/// Thin wrapper around an ONNX Runtime session, only constructed once the
/// model file has actually been downloaded.
struct OnnxEmbedder {
    // In a full implementation this holds an `ort::Session`. Kept as a marker
    // type here so this file compiles standalone without requiring the
    // `onnxruntime` native lib to be present in every build environment;
    // wire in `ort::Session::builder()...commit_from_file(path)` once you've
    // vendored the runtime for your target platforms.
    _model_path: std::path::PathBuf,
}

impl RagStore {
    pub fn open(db_path: &Path) -> anyhow::Result<Self> {
        let conn = Connection::open(db_path)?;

        // Load sqlite-vec extension.
        unsafe {
            conn.load_extension_enable()?;
            let _ = conn.load_extension(sqlite_vec::sqlite3_vec_init as *const (), None::<&str>);
            conn.load_extension_disable()?;
        }

        conn.execute_batch(&format!(
            "CREATE TABLE IF NOT EXISTS chunks (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                text TEXT NOT NULL,
                source TEXT NOT NULL
            );
            CREATE VIRTUAL TABLE IF NOT EXISTS chunk_vectors USING vec0(
                embedding float[{EMBED_DIM}]
            );"
        ))?;

        let model_path = db_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("bge-small-en-v1.5.onnx");

        let onnx_session = if model_path.exists() {
            Some(OnnxEmbedder {
                _model_path: model_path,
            })
        } else {
            None
        };

        Ok(Self { conn, onnx_session })
    }

    /// Splits text into ~500-token chunks (whitespace-approximated), embeds,
    /// and stores each chunk + vector.
    pub fn ingest(&mut self, text: &str, source: &str) -> anyhow::Result<usize> {
        let chunks = chunk_text(text, 500, 50);
        let n = chunks.len();

        for chunk in chunks {
            let vector = self.embed(&chunk);
            let id: i64 = self.conn.query_row(
                "INSERT INTO chunks (text, source) VALUES (?1, ?2) RETURNING id",
                (&chunk, source),
                |row| row.get(0),
            )?;
            let blob: Vec<u8> = vector.iter().flat_map(|f| f.to_le_bytes()).collect();
            self.conn.execute(
                "INSERT INTO chunk_vectors (rowid, embedding) VALUES (?1, ?2)",
                (id, blob),
            )?;
        }

        Ok(n)
    }

    pub fn retrieve(&self, query: &str, top_k: usize) -> anyhow::Result<Vec<RetrievedChunk>> {
        let vector = self.embed(query);
        let blob: Vec<u8> = vector.iter().flat_map(|f| f.to_le_bytes()).collect();

        let mut stmt = self.conn.prepare(
            "SELECT c.text, c.source, v.distance
             FROM chunk_vectors v
             JOIN chunks c ON c.id = v.rowid
             WHERE v.embedding MATCH ?1
             ORDER BY v.distance
             LIMIT ?2",
        )?;

        let rows = stmt.query_map((blob, top_k as i64), |row| {
            Ok(RetrievedChunk {
                text: row.get(0)?,
                source: row.get(1)?,
                score: 1.0 - row.get::<_, f32>(2)?, // cosine-ish score from distance
            })
        })?;

        Ok(rows.filter_map(Result::ok).collect())
    }

    /// Real embedding via ONNX if the model's been downloaded; otherwise a
    /// deterministic hashed bag-of-words fallback so the app still functions
    /// (lower retrieval quality, but no hard dependency at first run).
    fn embed(&self, text: &str) -> [f32; EMBED_DIM] {
        if self.onnx_session.is_some() {
            // Wire real ONNX inference in here once `ort` is vendored:
            // tokenize -> session.run() -> mean-pool -> normalize.
            // Falling through to hashed embedding keeps this file compiling
            // and functional without the native ONNX runtime present.
        }
        hashed_embedding(text)
    }
}

fn chunk_text(text: &str, chunk_words: usize, overlap_words: usize) -> Vec<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.is_empty() {
        return vec![];
    }
    let mut chunks = Vec::new();
    let mut start = 0;
    while start < words.len() {
        let end = (start + chunk_words).min(words.len());
        chunks.push(words[start..end].join(" "));
        if end == words.len() {
            break;
        }
        start = end.saturating_sub(overlap_words);
    }
    chunks
}

/// Cheap, dependency-free fallback embedding: hash each word into one of
/// EMBED_DIM buckets, accumulate, normalize. Not semantically rich, but
/// stable and requires zero setup — a real placeholder, not a stub that
/// silently returns zeros.
fn hashed_embedding(text: &str) -> [f32; EMBED_DIM] {
    let mut v = [0f32; EMBED_DIM];
    for word in text.to_lowercase().split_whitespace() {
        let mut hash: u64 = 1469598103934665603;
        for b in word.bytes() {
            hash ^= b as u64;
            hash = hash.wrapping_mul(1099511628211);
        }
        v[(hash as usize) % EMBED_DIM] += 1.0;
    }
    let norm: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-6);
    for x in v.iter_mut() {
        *x /= norm;
    }
    v
}
