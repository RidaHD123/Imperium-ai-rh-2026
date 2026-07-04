// lib/memory.ts — rolling conversation summarization for effectively-infinite
// context. Every 20 messages, the last window gets summarized by a cheap
// call and stored to SQLite (via the Rust backend), instead of resending the
// entire raw transcript on every turn.

import { chatWithSelfConsistency } from "./imperium";

export interface Message {
  id: string;
  role: "user" | "assistant";
  content: string;
  createdAt: string;
}

const SUMMARIZE_EVERY = 20;

export class ConversationMemory {
  private messages: Message[] = [];
  private lastSummarizedIndex = 0;
  public summaries: string[] = [];

  addMessage(msg: Message) {
    this.messages.push(msg);
    if (this.messages.length - this.lastSummarizedIndex >= SUMMARIZE_EVERY) {
      // fire-and-forget; don't block the UI on summarization
      void this.summarizeWindow();
    }
  }

  private async summarizeWindow() {
    const window = this.messages.slice(this.lastSummarizedIndex, this.lastSummarizedIndex + SUMMARIZE_EVERY);
    this.lastSummarizedIndex += window.length;

    const transcript = window.map((m) => `${m.role}: ${m.content}`).join("\n");
    const prompt = `Summarize the key facts, decisions, and open threads from this conversation excerpt in 3-6 dense bullet points. Do not editorialize.\n\n${transcript}`;

    try {
      const result = await chatWithSelfConsistency(prompt, 1, { useRag: false });
      this.summaries.push(result.finalAnswer);
      await this.persistSummary(result.finalAnswer, window);
    } catch (e) {
      console.error("summarization failed, will retry on next window", e);
      // Roll back the index so this window gets retried later rather than
      // silently losing it.
      this.lastSummarizedIndex -= window.length;
    }
  }

  private async persistSummary(summary: string, window: Message[]) {
    await fetch("http://127.0.0.1:47821/memory/summary", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        summary,
        span_start: window[0]?.id,
        span_end: window[window.length - 1]?.id,
      }),
    }).catch((e) => console.error("failed to persist summary", e));
  }

  /** Builds the effective context sent to the model: all summaries + the
   * most recent unsummarized messages, instead of the full raw history. */
  buildContext(): string {
    const recent = this.messages.slice(this.lastSummarizedIndex);
    const summaryBlock = this.summaries.length
      ? `Earlier conversation summary:\n${this.summaries.join("\n")}\n\n`
      : "";
    const recentBlock = recent.map((m) => `${m.role}: ${m.content}`).join("\n");
    return `${summaryBlock}${recentBlock}`;
  }
}
