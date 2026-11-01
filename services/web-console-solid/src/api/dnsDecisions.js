// Blocked names and the one-click allow (ADR 0062).
import { request } from './client.js';

// Names blocked for this sandbox in the last seven days.
export function blockedNames(sandboxId) {
  return request(`sandboxes/${sandboxId}/blocked-names`);
}

// Allow a name here; `minutes` of null allows permanently.
export function allowName(sandboxId, name, minutes = null) {
  return request(`sandboxes/${sandboxId}/blocked-names`, {
    method: 'POST',
    body: { name, minutes },
  });
}
