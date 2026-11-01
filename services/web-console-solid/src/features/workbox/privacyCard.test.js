import test from 'node:test';
import assert from 'node:assert/strict';

import {
  canAllow,
  canReveal,
  countsFromSummary,
  modeHelp,
  modeLabel,
  modeTone,
} from './privacyCard.js';

test('each mode explains what it does to the content', () => {
  assert.match(modeHelp('observe'), /sent unchanged/);
  assert.match(modeHelp('strict'), /block/);
  assert.match(modeHelp('review'), /replaced/);
  assert.match(modeHelp('off'), /Nothing is inspected/);
});

test('a mode that was not read yet is not explained as a real one', () => {
  assert.match(modeHelp(null), /not read yet/);
  assert.match(modeHelp('half-on'), /not read yet/);
  assert.equal(modeLabel('half-on'), 'unknown');
  assert.equal(modeTone('half-on'), 'muted');
});

test('the mode is named and coloured the same way in both views', () => {
  assert.equal(modeLabel('REVIEW'), 'Review');
  assert.equal(modeTone('strict'), 'ok');
  assert.equal(modeTone('off'), 'bad');
});

test('a summary without numbers counts as nothing, not as unknown', () => {
  assert.deepEqual(countsFromSummary(null), {
    blocked: 0,
    replaced: 0,
    redacted: 0,
    forwarded: 0,
    wouldBlock: 0,
    wouldReplace: 0,
  });
});

test('the counts of a summary are read, including the would-have ones', () => {
  assert.deepEqual(
    countsFromSummary({
      blocked: 3,
      replaced: 5,
      redacted: 1,
      forwarded: 12,
      would_block: 2,
      would_replace: 4,
    }),
    { blocked: 3, replaced: 5, redacted: 1, forwarded: 12, wouldBlock: 2, wouldReplace: 4 },
  );
});

test('a count that is not a number is zero, never NaN in a tile', () => {
  const counts = countsFromSummary({ blocked: 'x', replaced: -3, forwarded: '7' });
  assert.equal(counts.blocked, 0);
  assert.equal(counts.replaced, 0);
  assert.equal(counts.forwarded, 7);
});

test('an operator allows anywhere, a member only on their own sandbox', () => {
  assert.equal(canAllow('operator', false), true);
  assert.equal(canAllow('admin', false), true);
  assert.equal(canAllow('member', true), true);
  assert.equal(canAllow('member', false), false);
});

test('a viewer cannot allow, not even on a sandbox they own', () => {
  assert.equal(canAllow('viewer', true), false);
  assert.equal(canAllow(null, true), false);
});

test('showing a value once is refused in strict mode, where nothing was kept', () => {
  assert.equal(canReveal('admin', true, 'strict'), false);
  assert.equal(canReveal('admin', true, 'off'), false);
});

test('an admin may show a value once in observe and review', () => {
  assert.equal(canReveal('admin', false, 'observe'), true);
  assert.equal(canReveal('admin', false, 'review'), true);
});

test('the owner may show a value once in review, an operator only on their own', () => {
  assert.equal(canReveal('member', true, 'review'), true);
  assert.equal(canReveal('operator', true, 'review'), true);
  assert.equal(canReveal('operator', false, 'review'), false);
  assert.equal(canReveal('member', false, 'review'), false);
});

test('the mode decides before the role does', () => {
  assert.equal(canReveal('member', true, null), false);
  assert.equal(canReveal('viewer', true, 'observe'), false);
});
