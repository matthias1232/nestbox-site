// Per-sandbox blocked counts for the sandbox list (ADR 0062).
import { request, query } from './client.js';

export function summary(params = {}) {
  return request(`traffic/summary${query(params)}`);
}

export function blockedTargets(params = {}) {
  return request(`traffic/blocked-targets${query(params)}`);
}
