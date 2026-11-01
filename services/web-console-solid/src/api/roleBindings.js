// Role bindings with site and environment scope (ADR 0064).
import { request, query } from './client.js';

export function list(params = {}) {
  return request(`role-bindings${query(params)}`);
}

export function create(body) {
  return request('role-bindings', { method: 'POST', body });
}

export function remove(id) {
  return request(`role-bindings/${id}`, { method: 'DELETE' });
}
