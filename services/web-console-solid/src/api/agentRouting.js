// Does subscription traffic go through the accounting proxy (ADR 0059)?
import { request } from './client.js';

// The routing choice of one sandbox.
export function get(sandboxId) {
  return request(`sandboxes/${sandboxId}/agent-routing`);
}

// Change it; the agent files are rewritten and idle agents restart.
export function set(sandboxId, subscriptionViaAccounting) {
  return request(`sandboxes/${sandboxId}/agent-routing`, {
    method: 'PUT',
    body: { subscription_via_accounting: subscriptionViaAccounting },
  });
}
