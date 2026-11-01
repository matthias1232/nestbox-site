// What each field of an MCP server means, what it accepts, and how an
// attachment's status reads, in one place.

// Why a stdio server is still checkable although nothing crosses the boundary.
// Used wherever the console explains what a stdio attachment means.
export const STDIO_CHECK_NOTE =
  'Runs inside the sandbox; Nestbox starts it briefly to check that it answers.';

export const MCP_HELP = {
  key: 'A short unique id: lowercase letters, digits and dashes. Example: github. It cannot be changed later.',
  name: 'What people see in lists. Example: GitHub.',
  transport:
    'http: the server answers HTTP requests, so every call crosses the sandbox boundary and shows up in the log and the traffic. sse: the same with server-sent events. stdio: the server runs as a program inside the sandbox; its calls cross nothing and are not logged, but Nestbox starts it briefly to check that it answers and to read its tool list.',
  endpoint:
    'http and sse only: the URL of the server, for example https://api.githubcopilot.com/mcp/. Attaching it allows exactly this host and port for the sandbox, nothing else.',
  command: 'stdio only: the program to start, for example npx.',
  args: 'stdio only: its arguments, one per line. Example: -y then @modelcontextprotocol/server-filesystem.',
  auth_type:
    'none: no credential. token: a bearer token the sandbox gets in an environment variable. oauth: the server signs you in itself.',
  env_slots:
    'Names of environment variables the server needs, one per line. Only names: the value is set in the sandbox, never stored here. The first one is the token for auth type token. Example: GITHUB_PERSONAL_ACCESS_TOKEN.',
  packs: 'Which agents may use it, one pack key per line (claude-code, opencode, hermes …). Empty means every agent.',
  enabled: 'A disabled server stays in the registry but cannot be attached to new sandboxes.',
  description: 'One sentence on what the tools are for. Shown in the list.',
};

// How one attachment reads in a list: a colour, a label and the sentence under
// it. `attachment` is one row of `GET /sandboxes/{id}/mcp/servers` with
// `status`, `tools`, `last_error`, `last_seen_at` and `enabled`.
//
// `now` is a parameter so a list renders every row against the same moment and
// the result is testable. A failure carries its reason: an "error" with no
// sentence tells nobody what to fix, which is what this replaces.
export function statusView(attachment, now = Date.now()) {
  const item = attachment || {};
  if (item.enabled === false) {
    return {
      tone: 'muted',
      label: 'disabled',
      detail: 'Attached, but switched off: Nestbox does not check it.',
    };
  }
  const status = item.status || 'unknown';
  const tools = Array.isArray(item.tools) ? item.tools.length : 0;
  if (status === 'connected') {
    return {
      tone: 'ok',
      label: `connected · ${tools} ${tools === 1 ? 'tool' : 'tools'}`,
      detail: '',
    };
  }
  if (status === 'error') {
    return {
      tone: 'bad',
      label: 'error',
      detail: item.last_error || 'The last check failed without leaving a reason.',
    };
  }
  if (status === 'disconnected') {
    return {
      tone: 'warn',
      label: 'disconnected',
      detail: item.last_error || `The last check got no answer (${checkedAgo(item.last_seen_at, now)}).`,
    };
  }
  return {
    tone: 'info',
    label: 'not checked yet',
    detail: 'Nestbox checks it within 2 minutes.',
  };
}

// When the last check ran, in words. An attachment is checked on attach and
// then by the sweep, so "never" is a real state and not an error.
export function checkedAgo(at, now = Date.now()) {
  const then = at ? Date.parse(at) : Number.NaN;
  if (Number.isNaN(then)) return 'never';
  const seconds = Math.max(0, Math.round((now - then) / 1000));
  if (seconds < 10) return 'just now';
  if (seconds < 60) return `${seconds} s ago`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes} min ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} h ago`;
  return `${Math.floor(hours / 24)} d ago`;
}

