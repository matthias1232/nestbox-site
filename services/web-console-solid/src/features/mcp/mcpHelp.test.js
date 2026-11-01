import test from 'node:test';
import assert from 'node:assert/strict';
import { MCP_HELP, STDIO_CHECK_NOTE, checkedAgo, statusView } from './mcpHelp.js';

test('every field of the MCP server form has an explanation with substance', () => {
  for (const field of ['key', 'name', 'transport', 'endpoint', 'command', 'args', 'auth_type', 'env_slots', 'packs', 'enabled', 'description']) {
    assert.ok(MCP_HELP[field] && MCP_HELP[field].length > 25, `${field} is not explained`);
  }
});

test('a stdio transport is explained as checkable, not as a blind spot', () => {
  assert.match(MCP_HELP.transport, /starts it briefly/);
  assert.match(STDIO_CHECK_NOTE, /starts it briefly/);
  assert.doesNotMatch(STDIO_CHECK_NOTE, /not observable/);
});

test('a connected attachment shows its tool count in the label', () => {
  const view = statusView({ status: 'connected', tools: [{ name: 'a' }, { name: 'b' }] });
  assert.equal(view.tone, 'ok');
  assert.equal(view.label, 'connected · 2 tools');
  assert.equal(view.detail, '');
});

test('a connected attachment with one tool does not say "1 tools"', () => {
  assert.equal(statusView({ status: 'connected', tools: [{ name: 'a' }] }).label, 'connected · 1 tool');
});

test('a connected attachment with no tool list still reads connected', () => {
  assert.equal(statusView({ status: 'connected', tools: null }).label, 'connected · 0 tools');
});

test('an error carries its reason as the detail', () => {
  const view = statusView({ status: 'error', last_error: 'python3 exited 1: no such tool' });
  assert.equal(view.tone, 'bad');
  assert.equal(view.label, 'error');
  assert.equal(view.detail, 'python3 exited 1: no such tool');
});

test('an error without a recorded reason still says something', () => {
  assert.ok(statusView({ status: 'error' }).detail.length > 10);
});

test('an unchecked attachment is not a failure and says it will be checked', () => {
  const view = statusView({ status: 'unknown' });
  assert.equal(view.tone, 'info');
  assert.equal(view.label, 'not checked yet');
  assert.match(view.detail, /2 minutes/);
});

test('a missing status is treated as not checked yet', () => {
  assert.equal(statusView({}).label, 'not checked yet');
});

test('a disconnected attachment warns and keeps its reason', () => {
  const view = statusView(
    { status: 'disconnected', last_error: 'the sandbox is stopped', last_seen_at: '2026-10-31T10:00:00Z' },
    Date.parse('2026-10-31T10:00:30Z'),
  );
  assert.equal(view.tone, 'warn');
  assert.equal(view.label, 'disconnected');
  assert.equal(view.detail, 'the sandbox is stopped');
});

test('a disabled attachment is muted and explained instead of erroring', () => {
  const view = statusView({ status: 'error', enabled: false, last_error: 'stale' });
  assert.equal(view.tone, 'muted');
  assert.equal(view.label, 'disabled');
});

test('a check that just ran reads as just now', () => {
  const now = Date.parse('2026-10-31T10:00:00Z');
  assert.equal(checkedAgo('2026-10-31T09:59:55Z', now), 'just now');
});

test('seconds, minutes, hours and days each get their own unit', () => {
  const now = Date.parse('2026-10-31T10:00:00Z');
  assert.equal(checkedAgo('2026-10-31T09:59:15Z', now), '45 s ago');
  assert.equal(checkedAgo('2026-10-31T09:55:00Z', now), '5 min ago');
  assert.equal(checkedAgo('2026-10-31T07:00:00Z', now), '3 h ago');
  assert.equal(checkedAgo('2026-10-28T10:00:00Z', now), '3 d ago');
});

test('a timestamp in the future does not read as a negative age', () => {
  const now = Date.parse('2026-10-31T10:00:00Z');
  assert.equal(checkedAgo('2026-10-31T10:00:30Z', now), 'just now');
});

test('an attachment that was never checked reads as never', () => {
  assert.equal(checkedAgo(null, Date.now()), 'never');
  assert.equal(checkedAgo('not a date', Date.now()), 'never');
});
