// Which MCP tools a scope may call (ADR 0062).
import { request, query } from './client.js';

export function get(params = {}) {
  return request(`mcp-tool-allowlist${query(params)}`);
}

export function set(body) {
  return request('mcp-tool-allowlist', { method: 'PUT', body });
}
