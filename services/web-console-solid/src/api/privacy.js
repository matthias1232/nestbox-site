// Content privacy: the DLP policy, a single test of the filter, the incidents it
// records, and the admin purge.

import { request, query } from './client.js';

// The environment default (no sandbox id) or one sandbox's own settings.
// The answer carries both the stored settings and the detector catalog.
export const settings = (sandboxId) =>
  request(`privacy/settings${query({ sandbox_id: sandboxId })}`);

// Replaces the whole settings row, so the body always carries every field.
export const saveSettings = (body) => request('privacy/settings', { method: 'PUT', body });

// One test of the filter with the policy in force. It answers what would
// happen; the console never sends the content anywhere else.
export const inspect = (body) => request('privacy/inspect', { method: 'POST', body });

export const incidents = (sandboxId, limit = 50) =>
  request(
    `privacy/incidents${
      sandboxId && typeof sandboxId === 'object'
        ? query(sandboxId)
        : query({ sandbox_id: sandboxId, limit })
    }`,
  );

// Admin: remove incident rows older than a day count.
export const purge = (days) => request('privacy/purge', { method: 'POST', body: { days } });

// The download link of the filtered export; the browser appends the cookie.
export function exportUrl(params = {}) {
  return `/api/v1/privacy/incidents/export${query(params)}`;
}

// Counts by action and detector.
export function summary(params = {}) {
  return request(`privacy/summary${query(params)}`);
}

// The allowlist: allowed values by fingerprint.
export function allowlist() {
  return request('privacy/allowlist');
}

export function addAllow(body) {
  return request('privacy/allowlist', { method: 'POST', body });
}

export function removeAllow(id) {
  return request(`privacy/allowlist/${id}`, { method: 'DELETE' });
}

// Allow the value of one incident (scope: sandbox | environment).
export function allowIncident(id, body) {
  return request(`privacy/incidents/${id}/allow`, { method: 'POST', body });
}

// Show a found value once; the second call is gone.
export function reveal(id) {
  return request(`privacy/incidents/${id}/reveal`, { method: 'POST', body: {} });
}

// The organisation base policy.
export function orgSettings() {
  return request('privacy/settings/org');
}

export function putOrgSettings(body) {
  return request('privacy/settings/org', { method: 'PUT', body });
}

// Chat re-scans with a local model.
export function rescans(params = {}) {
  return request(`privacy/rescans${query(params)}`);
}

export function startRescan(body) {
  return request('privacy/rescans', { method: 'POST', body });
}

// Remove this sandbox's own policy so the environment (or organisation) applies again.
export const clearSettings = (sandboxId) =>
  request(`privacy/settings/${sandboxId}`, { method: 'DELETE' });
