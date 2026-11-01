// MCP servers of this sandbox: what is attached, whether it answers (and why
// it does not), which tools it offers, and the calls the proxy saw on the wire.
//
// Every attachment can be checked on demand: "Check now" asks the server for
// its tool list from inside the sandbox and records the answer, so a failure
// shows its reason here instead of a status nobody can act on.
import { For, Show, createSignal } from 'solid-js';
import * as deck from '../../api/deck.js';
import { usePolling } from '../../components/Poll.js';
import { checkedAgo, statusView } from '../mcp/mcpHelp.js';

export default function McpTab(props) {
  const id = () => props.sandbox.id;
  const [attached, setAttached] = createSignal([]);
  const [registry, setRegistry] = createSignal([]);
  const [calls, setCalls] = createSignal([]);
  const [choice, setChoice] = createSignal('');
  const [checking, setChecking] = createSignal(null); // server key being checked
  const [error, setError] = createSignal(null);
  const [message, setMessage] = createSignal(null);

  const poll = usePolling(async () => {
    const [a, r, c] = await Promise.all([deck.mcpAttached(id()), deck.mcpRegistry(), deck.mcpCalls(id(), 30).catch(() => ({ items: [] }))]);
    return { a, r, c };
  }, { everyMs: 5000, onData: ({ a, r, c }) => { setAttached(a.items || []); setRegistry(r.items || []); setCalls(c.items || []); setError(null); }, onError: (e) => setError(e.message) });

  async function run(action, done) {
    setError(null); setMessage(null);
    try { await action(); if (done) setMessage(done); await poll.refresh(); } catch (e) { setError(e.message); }
  }
  const free = () => registry().filter((s) => !attached().some((a) => a.server_key === s.key) && s.enabled !== false);
  const toolCount = (s) => (Array.isArray(s.tools) ? s.tools.length : 0);
  const view = (s) => statusView(s, Date.now());

  // Ask one server for its tool list and say what came back. The answer is the
  // attachment itself, so the row shows the outcome even before the poll runs.
  async function check(s) {
    setChecking(s.server_key);
    setError(null);
    setMessage(null);
    try {
      const updated = await deck.mcpDiscover(id(), s.server_key);
      const outcome = statusView(updated, Date.now());
      setMessage(outcome.detail ? `${s.server_key}: ${outcome.label} — ${outcome.detail}` : `${s.server_key}: ${outcome.label}.`);
      await poll.refresh();
    } catch (e) {
      setError(e.message);
    } finally {
      setChecking(null);
    }
  }

  return (
    <section class="tab-panel">
      <Show when={error()}><p class="error">{error()}</p></Show>
      <Show when={message()}><p class="notice">{message()}</p></Show>
      <div class="controls">
        <select value={choice()} onChange={(e) => setChoice(e.currentTarget.value)}>
          <option value="">attach a server…</option>
          <For each={free()}>{(s) => <option value={s.key}>{s.name} ({s.transport})</option>}</For>
        </select>
        <button class="primary tiny" disabled={!choice()} onClick={() => run(() => deck.mcpAttach(id(), choice()), 'Attached. Nestbox checks it within two minutes, or press “Check now”.')}>Attach</button>
      </div>

      <Show when={attached().length} fallback={<p class="muted">No MCP server is attached to this sandbox.</p>}>
        <div class="table-scroll"><table>
          <thead><tr><th>Server</th><th>Status</th><th>Tools</th><th>Last checked</th><th /></tr></thead>
          <tbody>
            <For each={attached()}>
              {(s) => (
                <tr>
                  <td class="mono">{s.server_key}</td>
                  <td>
                    <span class={`badge ${view(s).tone}`} title={view(s).detail || view(s).label}><i />{view(s).label}</span>
                    <Show when={view(s).detail}><small class="muted block">{view(s).detail}</small></Show>
                  </td>
                  <td class="small">{toolCount(s)}<Show when={toolCount(s)}><small class="muted block">{s.tools.slice(0, 6).map((t) => t.name).join(', ')}</small></Show></td>
                  <td class="small">{checkedAgo(s.last_seen_at)}</td>
                  <td class="actions">
                    <button class="tiny" disabled={s.enabled === false || checking() === s.server_key} onClick={() => check(s)}>{checking() === s.server_key ? 'Checking…' : 'Check now'}</button>
                    <button class="tiny" onClick={() => run(() => deck.mcpDetach(id(), s.server_key), 'Detached.')}>Detach</button>
                  </td>
                </tr>
              )}
            </For>
          </tbody>
        </table></div>
      </Show>

      <h3>Calls seen on the wire</h3>
      <Show when={calls().length} fallback={<p class="muted small">No MCP call has crossed the proxy yet.</p>}>
        <table class="dense"><thead><tr><th>Time</th><th>Server</th><th>Method</th><th>Tool</th><th>ms</th><th /></tr></thead><tbody>
          <For each={calls()}>
            {(c) => <tr class={c.is_error ? 'row-deny' : ''}><td class="mono small">{String(c.ts).slice(11, 19)}</td><td class="mono small">{c.server_key || c.server_host}</td><td class="mono small">{c.method}</td><td class="mono small">{c.tool_name || ''}</td><td class="mono small">{c.duration_ms ?? ''}</td><td class="small">{c.is_error ? 'error' : ''}</td></tr>}
          </For>
        </tbody></table>
      </Show>
    </section>
  );
}
