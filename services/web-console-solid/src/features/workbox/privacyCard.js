// The logic behind the Privacy card in the Workbox and the Privacy tab in the
// Admin Center, kept out of the components so it can be tested without a DOM:
// what a mode means, how the summary counts read, and who may allow a value or
// show it once.
//
// Nothing here decides what the server permits; it only decides which button is
// worth offering. A button left hidden that the server would have allowed costs
// a click in the environment policy; an offered button the server refuses costs
// a failure the user cannot explain.

// One sentence per mode, in the order the decision gets stronger. The ids are
// the server's spellings, not display names.
const MODE_HELP = {
  off: 'Nothing is inspected: content passes through unchanged and no findings are recorded.',
  observe: 'Every enabled detector runs and its findings are recorded, but the content is sent unchanged.',
  review: 'A finding is replaced with a fake before the content is sent; nothing is blocked.',
  strict: 'Secrets and financial identifiers block the request instead of being replaced.',
};

// The display name of each mode, so the tab and the card name it the same way.
const MODE_LABEL = {
  off: 'Off',
  observe: 'Observe',
  review: 'Review',
  strict: 'Strict',
};

// The badge tone per mode. The strongest mode is the safe one; "off" is the one
// that asks for a second look, not the accidental default it looks like.
const MODE_TONE = {
  off: 'bad',
  observe: 'warn',
  review: 'info',
  strict: 'ok',
};

// The modes that keep the original value next to the finding, which is what
// makes it possible to show it once. Strict never stored it, and off found
// nothing.
const REVEALING_MODES = new Set(['observe', 'review']);

// Roles that act on any sandbox of the environment without being its owner.
const EDITING_ROLES = new Set(['operator', 'admin']);

// The known spelling of a mode, or an empty string: an unknown or missing mode
// is answered by the caller, never silently turned into a default.
function knownMode(mode) {
  const key = String(mode || '').trim().toLowerCase();
  return Object.prototype.hasOwnProperty.call(MODE_HELP, key) ? key : '';
}

// What the mode does to the content, in one sentence.
export function modeHelp(mode) {
  const key = knownMode(mode);
  if (!key) return 'The mode was not read yet, so this page cannot say what is filtered.';
  return MODE_HELP[key];
}

// The mode as it is shown in a badge.
export function modeLabel(mode) {
  const key = knownMode(mode);
  return key ? MODE_LABEL[key] : 'unknown';
}

// The badge tone of the mode, for `badge ok|warn|bad|info|muted`.
export function modeTone(mode) {
  const key = knownMode(mode);
  return key ? MODE_TONE[key] : 'muted';
}

// The counts of one summary answer, with `0` for anything the server did not
// send and for anything that is not a count.
//
// A missing number and a zero must not look different here: both mean "nothing
// of this kind happened as far as the console knows". A string is accepted
// because the export endpoint answers in text.
export function countsFromSummary(summary) {
  const source = summary || {};
  const count = (value) => {
    const number = Number(value);
    if (!Number.isFinite(number) || number <= 0) return 0;
    return Math.trunc(number);
  };
  return {
    blocked: count(source.blocked),
    replaced: count(source.replaced),
    redacted: count(source.redacted),
    forwarded: count(source.forwarded),
    wouldBlock: count(source.would_block),
    wouldReplace: count(source.would_replace),
  };
}

// Whether this person may allow one found value: an operator or an admin
// anywhere, a member on a sandbox they own. A viewer is read-only, even on a
// sandbox of their own.
export function canAllow(role, isOwner) {
  if (EDITING_ROLES.has(role)) return true;
  if (role !== 'member') return false;
  return Boolean(isOwner);
}

// Whether this person may show one found value once: an admin anywhere, the
// owner on their own sandbox, and only while the mode keeps the original.
//
// An unknown mode hides the button for everyone but an admin, because an
// offered "Show once" that answers 410 is worse than no button at all.
export function canReveal(role, isOwner, mode) {
  if (!REVEALING_MODES.has(knownMode(mode))) return false;
  if (role === 'admin') return true;
  if (role === 'viewer' || !role) return false;
  return Boolean(isOwner);
}
