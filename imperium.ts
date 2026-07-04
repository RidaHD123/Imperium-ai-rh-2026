// lib/imperium.ts — client-side orchestration on top of the Rust backend.
//
// The Rust /chat endpoint already fans a request out to N samples when asked.
// This module adds the "vote" half of self-consistency (pick the most
// consistent answer among samples) and a simple 3-branch Tree-of-Thoughts
// wrapper for reasoning-heavy prompts. Both are real, working strategies —
// what they buy you is *more reliable single answers*, not smarter models.

const BACKEND = "http://127.0.0.1:47821";

export interface ChatOptions {
  forceProvider?: "claude" | "gpt5" | "muse";
  samples?: number;
  useRag?: boolean;
}

export interface ChatResult {
  provider: string;
  taskKind: string;
  finalAnswer: string;
  allCompletions: string[];
  agreementScore: number; // fraction of completions matching the chosen cluster
}

async function rawChat(prompt: string, opts: ChatOptions = {}) {
  const res = await fetch(`${BACKEND}/chat`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      prompt,
      force_provider: opts.forceProvider ?? null,
      samples: opts.samples ?? 1,
      use_rag: opts.useRag ?? true,
    }),
  });
  if (!res.ok) {
    throw new Error(`backend /chat failed: ${res.status} ${await res.text()}`);
  }
  return (await res.json()) as {
    provider: string;
    task_kind: string;
    completions: string[];
    rag_context_used: boolean;
  };
}

/**
 * Self-consistency: request N samples, cluster by rough similarity
 * (normalized token overlap — cheap, no extra API calls needed), return the
 * largest cluster's representative answer plus an honest agreement score.
 */
export async function chatWithSelfConsistency(
  prompt: string,
  n = 5,
  opts: ChatOptions = {}
): Promise<ChatResult> {
  const { provider, task_kind, completions } = await rawChat(prompt, {
    ...opts,
    samples: n,
  });

  const clusters = clusterBySimilarity(completions);
  const largest = clusters.reduce((a, b) => (b.length > a.length ? b : a), clusters[0] ?? []);
  const finalAnswer = largest[0] ?? completions[0] ?? "";

  return {
    provider,
    taskKind: task_kind,
    finalAnswer,
    allCompletions: completions,
    agreementScore: completions.length ? largest.length / completions.length : 0,
  };
}

/**
 * 3-branch Tree-of-Thoughts: ask the model to consider three distinct
 * framings, then run a final synthesis pass that picks/merges the strongest.
 * This costs 4 calls total (3 branches + 1 synthesis) — use it for prompts
 * that are actually reasoning-heavy, not for simple factual lookups.
 */
export async function chatWithTreeOfThoughts(
  prompt: string,
  opts: ChatOptions = {}
): Promise<ChatResult> {
  const branchPrompts = [
    `${prompt}\n\n(Consider this via the most conventional, standard approach.)`,
    `${prompt}\n\n(Consider this via a contrarian or unconventional approach.)`,
    `${prompt}\n\n(Consider this by starting from edge cases and failure modes first.)`,
  ];

  const branchResults = await Promise.all(
    branchPrompts.map((p) => rawChat(p, { ...opts, samples: 1 }))
  );

  const branches = branchResults.map((r, i) => `Branch ${i + 1}:\n${r.completions[0]}`).join("\n\n");

  const synthesisPrompt = `You were given three independent reasoning branches for this task:\n\n${prompt}\n\n${branches}\n\nSynthesize the strongest final answer, explicitly noting which branch(es) it drew from and why the others were weaker.`;

  const synthesis = await rawChat(synthesisPrompt, { ...opts, samples: 1 });

  return {
    provider: synthesis.provider,
    taskKind: synthesis.task_kind,
    finalAnswer: synthesis.completions[0] ?? "",
    allCompletions: [...branchResults.flatMap((r) => r.completions), ...synthesis.completions],
    agreementScore: 1, // synthesis is a single deliberate merge, not a vote
  };
}

/** Cheap Jaccard-similarity clustering over token sets — no embedding model required. */
function clusterBySimilarity(completions: string[], threshold = 0.6): string[][] {
  const tokenSets = completions.map((c) => new Set(c.toLowerCase().split(/\W+/).filter(Boolean)));
  const clusters: string[][] = [];
  const assigned = new Array(completions.length).fill(false);

  for (let i = 0; i < completions.length; i++) {
    if (assigned[i]) continue;
    const cluster = [completions[i]];
    assigned[i] = true;
    for (let j = i + 1; j < completions.length; j++) {
      if (assigned[j]) continue;
      if (jaccard(tokenSets[i], tokenSets[j]) >= threshold) {
        cluster.push(completions[j]);
        assigned[j] = true;
      }
    }
    clusters.push(cluster);
  }
  return clusters;
}

function jaccard(a: Set<string>, b: Set<string>): number {
  if (a.size === 0 && b.size === 0) return 1;
  let intersection = 0;
  for (const x of a) if (b.has(x)) intersection++;
  const union = a.size + b.size - intersection;
  return union === 0 ? 0 : intersection / union;
}

export async function execCode(code: string, language: "python" | "calc") {
  const res = await fetch(`${BACKEND}/exec`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ code, language }),
  });
  return (await res.json()) as { stdout: string; stderr: string; ok: boolean };
}

export async function searchMemory(query: string, topK = 5) {
  const res = await fetch(`${BACKEND}/search`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ query, top_k: topK }),
  });
  return (await res.json()) as {
    matches: { text: string; source: string; score: number }[];
  };
}
