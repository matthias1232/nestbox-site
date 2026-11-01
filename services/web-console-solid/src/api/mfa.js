// TOTP second factor (ADR 0064).
import { request } from './client.js';

export function setup() {
  return request('auth/mfa/setup', { method: 'POST', body: {} });
}

export function verify(code) {
  return request('auth/mfa/verify', { method: 'POST', body: { code } });
}

export function disable(code) {
  return request('auth/mfa/disable', { method: 'POST', body: { code: code || '' } });
}
