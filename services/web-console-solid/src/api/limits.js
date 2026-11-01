// Per-sandbox ports, log size and request rate (ADR 0062).
import { request } from './client.js';

export function get(sandboxId) {
  return request(`sandboxes/${sandboxId}/limits`);
}

export function set(sandboxId, body) {
  return request(`sandboxes/${sandboxId}/limits`, { method: 'PUT', body });
}
