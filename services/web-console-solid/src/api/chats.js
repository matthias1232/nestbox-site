// Chat records with before/after (ADR 0061).
import { request, query } from './client.js';

// The records of one sandbox, preview only.
export function list(sandboxId, params = {}) {
  return request(`sandboxes/${sandboxId}/chats${query(params)}`);
}

// One record; the original only for permitted viewers.
export function get(sandboxId, chatId) {
  return request(`sandboxes/${sandboxId}/chats/${chatId}`);
}
