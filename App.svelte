<script lang="ts">
  import { chatWithSelfConsistency, chatWithTreeOfThoughts, execCode } from "./lib/imperium";
  import { ConversationMemory } from "./lib/memory";

  interface DisplayMessage {
    role: "user" | "assistant";
    content: string;
    meta?: string;
  }

  let input = $state("");
  let messages = $state<DisplayMessage[]>([]);
  let busy = $state(false);
  let mode = $state<"fast" | "self-consistency" | "tree-of-thoughts">("self-consistency");
  let showSettings = $state(false);
  let apiKeys = $state({ anthropic: "", openai: "", muse: "", search: "" });
  let codeInput = $state("");
  let codeOutput = $state("");
  let dragActive = $state(false);

  const memory = new ConversationMemory();

  async function send() {
    const prompt = input.trim();
    if (!prompt || busy) return;
    input = "";
    busy = true;

    const userMsg: DisplayMessage = { role: "user", content: prompt };
    messages = [...messages, userMsg];
    memory.addMessage({ id: crypto.randomUUID(), role: "user", content: prompt, createdAt: new Date().toISOString() });

    try {
      const result =
        mode === "tree-of-thoughts"
          ? await chatWithTreeOfThoughts(prompt)
          : await chatWithSelfConsistency(prompt, mode === "self-consistency" ? 5 : 1);

      const assistantMsg: DisplayMessage = {
        role: "assistant",
        content: result.finalAnswer,
        meta: `${result.provider} · ${result.taskKind} · agreement ${(result.agreementScore * 100).toFixed(0)}%`,
      };
      messages = [...messages, assistantMsg];
      memory.addMessage({
        id: crypto.randomUUID(),
        role: "assistant",
        content: result.finalAnswer,
        createdAt: new Date().toISOString(),
      });
    } catch (e) {
      messages = [
        ...messages,
        { role: "assistant", content: `Error reaching backend: ${e}. Is the Rust server running?` },
      ];
    } finally {
      busy = false;
    }
  }

  async function runCode() {
    if (!codeInput.trim()) return;
    const result = await execCode(codeInput, "python");
    codeOutput = result.ok ? result.stdout : `Error:\n${result.stderr}`;
  }

  function saveSettings() {
    // API keys are persisted via the Tauri backend into the OS keychain in a
    // full build; for the dev server they're passed as env vars to the Rust
    // process. Wire this call to a `tauri::api` invoke in a native build.
    localStorage.setItem("imperium-keys-configured", "true");
    showSettings = false;
  }

  function handleDrop(e: DragEvent) {
    e.preventDefault();
    dragActive = false;
    const files = e.dataTransfer?.files;
    if (!files?.length) return;
    for (const file of files) {
      const reader = new FileReader();
      reader.onload = () => {
        input += `\n\n[Attached file: ${file.name}]\n${reader.result}`;
      };
      reader.readAsText(file);
    }
  }
</script>

<main>
  <header>
    <h1>IMPERIUM <span class="rh">AI · RH</span></h1>
    <div class="controls">
      <select bind:value={mode}>
        <option value="fast">Fast (1 call)</option>
        <option value="self-consistency">Self-Consistency ×5</option>
        <option value="tree-of-thoughts">Tree-of-Thoughts</option>
      </select>
      <button onclick={() => (showSettings = !showSettings)}>Settings</button>
    </div>
  </header>

  {#if showSettings}
    <section class="settings">
      <label>Anthropic API Key <input type="password" bind:value={apiKeys.anthropic} /></label>
      <label>OpenAI API Key <input type="password" bind:value={apiKeys.openai} /></label>
      <label>Muse API Key <input type="password" bind:value={apiKeys.muse} /></label>
      <label>Search API Key <input type="password" bind:value={apiKeys.search} /></label>
      <button onclick={saveSettings}>Save</button>
    </section>
  {/if}

  <div
    class="chat"
    class:drag-active={dragActive}
    ondragover={(e) => { e.preventDefault(); dragActive = true; }}
    ondragleave={() => (dragActive = false)}
    ondrop={handleDrop}
  >
    {#each messages as msg}
      <div class="msg {msg.role}">
        <div class="bubble">{msg.content}</div>
        {#if msg.meta}<div class="meta">{msg.meta}</div>{/if}
      </div>
    {/each}
    {#if busy}<div class="msg assistant"><div class="bubble pulsing">thinking…</div></div>{/if}
    {#if dragActive}<div class="drop-overlay">Drop file to attach</div>{/if}
  </div>

  <form onsubmit={(e) => { e.preventDefault(); send(); }} class="composer">
    <textarea
      bind:value={input}
      placeholder="Ask IMPERIUM anything…"
      onkeydown={(e) => { if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); send(); } }}
    ></textarea>
    <button type="submit" disabled={busy}>Send</button>
  </form>

  <details class="code-runner">
    <summary>Code runner (Python)</summary>
    <textarea bind:value={codeInput} placeholder="print('hello from the sandbox')"></textarea>
    <button onclick={runCode}>Run</button>
    <pre>{codeOutput}</pre>
  </details>
</main>

<style>
  :global(body) {
    margin: 0;
    font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
    background: #0b0d12;
    color: #e6e8ec;
  }
  main {
    display: flex;
    flex-direction: column;
    height: 100vh;
    max-width: 900px;
    margin: 0 auto;
    padding: 0 1rem;
  }
  header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 1rem 0;
    border-bottom: 1px solid #1e222b;
  }
  h1 { font-size: 1.1rem; margin: 0; letter-spacing: 0.05em; }
  .rh { color: #d4af37; font-weight: 300; }
  .controls { display: flex; gap: 0.5rem; }
  select, button, input, textarea {
    background: #141822;
    color: #e6e8ec;
    border: 1px solid #262b38;
    border-radius: 6px;
    padding: 0.4rem 0.6rem;
    font-size: 0.85rem;
  }
  button { cursor: pointer; }
  button:hover { border-color: #d4af37; }
  .settings { display: flex; flex-direction: column; gap: 0.5rem; padding: 1rem; background: #10131b; border-radius: 8px; margin-top: 0.5rem; }
  .chat { flex: 1; overflow-y: auto; padding: 1rem 0; position: relative; }
  .chat.drag-active { outline: 2px dashed #d4af37; }
  .drop-overlay { position: absolute; inset: 0; display: flex; align-items: center; justify-content: center; background: rgba(11,13,18,0.85); font-size: 1.2rem; color: #d4af37; }
  .msg { margin-bottom: 1rem; display: flex; flex-direction: column; }
  .msg.user { align-items: flex-end; }
  .msg.assistant { align-items: flex-start; }
  .bubble { max-width: 75%; padding: 0.6rem 0.9rem; border-radius: 10px; white-space: pre-wrap; }
  .msg.user .bubble { background: #1d2433; }
  .msg.assistant .bubble { background: #161b26; border: 1px solid #262b38; }
  .bubble.pulsing { opacity: 0.6; }
  .meta { font-size: 0.7rem; color: #6b7280; margin-top: 0.2rem; }
  .composer { display: flex; gap: 0.5rem; padding: 1rem 0; }
  .composer textarea { flex: 1; resize: none; height: 2.4rem; }
  .code-runner { margin-bottom: 1rem; }
  .code-runner textarea { width: 100%; height: 4rem; margin-top: 0.5rem; }
  .code-runner pre { background: #0f1218; padding: 0.6rem; border-radius: 6px; overflow-x: auto; }
</style>
