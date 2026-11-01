// The compact privacy card of the Workbox: the mode this sandbox is filtered
// under, what the last day did, and the newest findings.
//
// The card is the place a user notices a blocked prompt, so it reads the same
// three endpoints the Privacy tab does and shows the newest few findings with
// the two actions that make sense right here: allow this value in this sandbox,
// or show it once. Everything longer — filters, settings, the environment
// policy — belongs to the tab, and "Show all" opens it.

import { Show, createMemo, createSignal, onCleanup, onMount } from 'solid-js';

import PrivacyIncidentList from '../../components/PrivacyIncidentList.jsx';
import Empty from '../../components/Empty.jsx';
import { usePolling } from '../../components/Poll.js';
import * as privacyApi from '../../api/privacy.js';
import * as sandboxApi from '../../api/sandboxes.js';
import { navigate } from '../../routing.js';
import { useSession } from '../../state/session.jsx';
import {
  canAllow,
  canReveal,
  countsFromSummary,
  modeHelp,
  modeLabel,
  modeTone,
} from './privacyCard.js';
import { onControl } from './useLive.js';

// How many findings the card shows. More than a handful stops being a glance.
const NEWEST = 5;
// A day of counters is cheap to re-read, and a missed event then costs a minute.
const EVERY_MS = 60000;
const DAY_MS = 24 * 60 * 60 * 1000;

// The incidents endpoint answers with an `items` envelope; a bare array is
// tolerated so a paging change cannot empty the card.
function asItems(answer) {
  if (Array.isArray(answer)) return answer;
  return Array.isArray(answer?.items) ? answer.items : [];
}

// The start of the window the card counts: the last 24 hours.
function lastDay() {
  return new Date(Date.now() - DAY_MS).toISOString();
}

// The mode badge, so the same words and colour appear in the tab.
function ModeBadge(props) {
  return (
    <span class={`badge ${modeTone(props.mode)}`} title={modeHelp(props.mode)}>
      <i />
      {modeLabel(props.mode)}
    </span>
  );
}

export default function PrivacyCard(props) {
  const session = useSession();

  const [settings, setSettings] = createSignal(null);
  const [summary, setSummary] = createSignal(null);
  const [incidents, setIncidents] = createSignal([]);
  const [owner, setOwner] = createSignal(props.control?.owner_user_id ?? null);
  const [failure, setFailure] = createSignal(null);
  const [notice, setNotice] = createSignal(null);
  const [busy, setBusy] = createSignal(false);
  // False until the first answer arrived: "nothing was filtered" and "not read
  // yet" must not look the same.
  const [loaded, setLoaded] = createSignal(false);

  const sandboxId = () => props.sandboxId;
  const identity = () => session.identity() || {};
  const mode = () => settings()?.settings?.mode ?? null;
  const counts = createMemo(() => countsFromSummary(summary()));
  const isOwner = createMemo(
    () =>
      Boolean(identity().user_id)
      && String(owner() || '') === String(identity().user_id),
  );
  const mayAllow = createMemo(() => canAllow(identity().role, isOwner()));
  const mayReveal = createMemo(() => canReveal(identity().role, isOwner(), mode()));

  // Three reads, each allowed to fail on its own: a summary that is not there
  // yet must not hide the findings that are.
  const poll = usePolling(
    async () => {
      const id = sandboxId();
      const from = lastDay();
      const [answerSettings, answerSummary, answerIncidents] = await Promise.allSettled([
        privacyApi.settings(id),
        privacyApi.summary({ sandbox_id: id, from }),
        privacyApi.incidents({ sandbox_id: id, limit: NEWEST }),
      ]);
      const problems = [];
      if (answerSettings.status === 'fulfilled') setSettings(answerSettings.value);
      else problems.push(`mode: ${answerSettings.reason?.message || 'not available'}`);
      if (answerSummary.status === 'fulfilled') setSummary(answerSummary.value);
      else problems.push(`counts: ${answerSummary.reason?.message || 'not available'}`);
      if (answerIncidents.status === 'fulfilled') setIncidents(asItems(answerIncidents.value));
      else problems.push(`findings: ${answerIncidents.reason?.message || 'not available'}`);
      setFailure(problems.length ? problems.join(' · ') : null);
      setLoaded(true);
      return null;
    },
    { everyMs: EVERY_MS },
  );

  // Someone else's change (another tab, the allowlist, the policy) arrives as an
  // event; the card reloads so it does not show a state that no longer exists.
  const stop = onControl(sandboxId, (event) => {
    if (event.what !== 'privacy' && event.what !== 'chat') return;
    poll.refresh();
  });
  onCleanup(stop);

  // The owner is missing from the sandbox row the page holds, so a member asks
  // the list once. An unknown owner hides the buttons; the server would refuse.
  onMount(async () => {
    if (['operator', 'admin'].includes(identity().role)) return;
    try {
      const page = await sandboxApi.list({ limit: 200 });
      const found = (page?.items || []).find((item) => item.id === sandboxId());
      setOwner(found?.owner_user_id ?? null);
    } catch {
      /* the buttons stay hidden */
    }
  });

  // Allowing from the card always means this sandbox: the environment scope is a
  // decision for the policy page, not for a compact card.
  async function allow(item) {
    setBusy(true);
    setFailure(null);
    setNotice(null);
    try {
      await privacyApi.allowIncident(item.id, { scope: 'sandbox' });
      setNotice('This value is allowed in this sandbox.');
      await poll.refresh();
    } catch (error) {
      setFailure(error.message || 'The value could not be allowed.');
    } finally {
      setBusy(false);
    }
  }

  // The component shows what this returns, and keeps it nowhere else: the value
  // stays out of this component's state by design.
  async function reveal(item) {
    setFailure(null);
    setNotice(null);
    try {
      const answer = await privacyApi.reveal(item.id);
      return answer?.value ?? answer;
    } catch (error) {
      setFailure(error.message || 'The value could not be shown.');
      return null;
    }
  }

  // The hash names the tab; the Admin Center reads `initialTab` from it once the
  // shell passes one, and until then it opens on the Dashboard.
  function showAll() {
    navigate(`/sandboxes/${sandboxId()}#privacy`);
  }

  return (
    <section class="wb-card">
      <div class="draft-head">
        <h2>Privacy</h2>
        <ModeBadge mode={mode()} />
      </div>
      <Show when={mode()} fallback={<p class="muted small">The mode is loading…</p>}>
        <p class="muted small">{modeHelp(mode())}</p>
      </Show>

      <Show when={mode() === 'observe'}>
        <div class="warn-note">
          Observe mode: nothing is filtered yet; the list shows what would have been blocked or
          replaced.
        </div>
      </Show>

      <Show when={failure()}>
        <p class="error small">{failure()}</p>
      </Show>
      <Show when={notice()}>
        <p class="notice small">{notice()}</p>
      </Show>

      <div class="cards">
        <article>
          <span>blocked</span>
          <b>{counts().blocked}</b>
          <small>the request never left</small>
        </article>
        <article>
          <span>replaced</span>
          <b>{counts().replaced}</b>
          <small>sent with a fake instead</small>
        </article>
        <article>
          <span>forwarded</span>
          <b>{counts().forwarded}</b>
          <small>sent unchanged</small>
        </article>
      </div>
      <p class="muted small">Last 24 hours.</p>
      <Show when={mode() === 'observe'}>
        <p class="muted small">
          Would have been blocked: {counts().wouldBlock}, replaced: {counts().wouldReplace}.
        </p>
      </Show>

      <Show
        when={incidents().length > 0}
        fallback={
          <Show when={loaded()} fallback={<p class="muted small">Reading the findings…</p>}>
            <Empty
              title="Nothing was filtered."
              hint="No detector found anything in this sandbox's content in the last 24 hours."
            />
          </Show>
        }
      >
        <PrivacyIncidentList
          items={incidents()}
          compact
          canReveal={mayReveal()}
          onAllow={mayAllow() ? allow : undefined}
          onReveal={mayReveal() ? reveal : undefined}
        />
      </Show>

      <div class="actions">
        <button class="secondary tiny" disabled={busy()} onClick={showAll}>
          Show all
        </button>
      </div>
    </section>
  );
}
