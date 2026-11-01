// The privacy view of one sandbox: the mode it is filtered under, what the
// filter did in a chosen window, every finding with an explanation, and the two
// settings that belong to this sandbox alone.
//
// The environment-wide policy and the allowlist live on the "Content privacy"
// page; this tab never changes them. Who may do what follows the API: an
// operator or an admin everywhere, a member on a sandbox they own, a viewer
// nowhere. The buttons are hidden rather than offered and then refused.

import { For, Show, createEffect, createMemo, createSignal, onCleanup } from 'solid-js';

import ConfirmDialog from '../../components/ConfirmDialog.jsx';
import Empty from '../../components/Empty.jsx';
import PrivacyIncidentList from '../../components/PrivacyIncidentList.jsx';
import PrivacySummary from '../../components/PrivacySummary.jsx';
import Segmented from '../../components/Segmented.jsx';
import { request } from '../../api/client.js';
import * as privacyApi from '../../api/privacy.js';
import * as sandboxApi from '../../api/sandboxes.js';
import { useSession } from '../../state/session.jsx';
import { canAllow, canReveal, modeHelp, modeLabel, modeTone } from '../workbox/privacyCard.js';
import { onControl } from '../workbox/useLive.js';

// The windows the summary offers. The incidents below it are the full list and
// do not follow this choice, because "load more" through a moving window would
// page over rows that are no longer in it.
const RANGES = [
  { value: '24h', label: '24 hours', ms: 24 * 60 * 60 * 1000 },
  { value: '7d', label: '7 days', ms: 7 * 24 * 60 * 60 * 1000 },
  { value: '30d', label: '30 days', ms: 30 * 24 * 60 * 60 * 1000 },
];

// The modes, in the order they get stronger; the labels come from the shared
// pure module so the Workbox card names them the same way.
const MODES = ['off', 'observe', 'review', 'strict'];

// The per-detector actions the server accepts.
const ACTIONS = ['block', 'redact', 'replace', 'allow'];

// How long an allowed value stays allowed.
const ALLOW_DURATIONS = [
  { value: 60, label: '1 hour' },
  { value: 1440, label: '1 day' },
  { value: null, label: 'until it is removed' },
];

// One page of findings. The list grows by "Load more", never by scrolling.
const PAGE = 25;

// The start of one of the windows above, as the API reads time.
function sinceFrom(range) {
  const chosen = RANGES.find((entry) => entry.value === range) || RANGES[0];
  return new Date(Date.now() - chosen.ms).toISOString();
}

// The incidents endpoint answers with an `items` envelope; a bare array is
// tolerated so a paging change cannot empty the list.
function asItems(answer) {
  if (Array.isArray(answer)) return answer;
  return Array.isArray(answer?.items) ? answer.items : [];
}

// The draft is the whole settings row, not a field: the server replaces the
// row, so a partial write would silently reset what the form did not carry.
function draftFrom(settings, catalog) {
  const saved = Array.isArray(settings?.detectors) ? settings.detectors : [];
  // An empty detector set means "every detector" on the server; the form shows
  // that as every box ticked, so a save cannot switch detection off by accident.
  const enabled = saved.length ? saved : catalog.map((detector) => detector.key);
  return {
    mode: settings?.mode || 'strict',
    detectors: enabled,
    actions: { ...(settings?.actions || {}) },
    block_cloud_egress: Boolean(settings?.block_cloud_egress),
    retention_days: Number.isFinite(settings?.retention_days) ? settings.retention_days : 30,
  };
}

// The mode badge, with the sentence explaining it as its tooltip.
function ModeBadge(props) {
  return (
    <span class={`badge ${modeTone(props.mode)}`} title={modeHelp(props.mode)}>
      <i />
      {modeLabel(props.mode)}
    </span>
  );
}

export default function PrivacyTab(props) {
  const session = useSession();

  const sandboxId = () => props.sandbox?.id;

  const [view, setView] = createSignal(null);
  const [draft, setDraft] = createSignal(null);
  const [summary, setSummary] = createSignal(null);
  const [summaryError, setSummaryError] = createSignal(null);
  const [items, setItems] = createSignal([]);
  const [nextCursor, setNextCursor] = createSignal(null);
  const [listError, setListError] = createSignal(null);
  const [listLoading, setListLoading] = createSignal(false);
  const [owner, setOwner] = createSignal(null);
  const [range, setRange] = createSignal('24h');
  const [detector, setDetector] = createSignal('');
  const [actionFilter, setActionFilter] = createSignal('');
  const [error, setError] = createSignal(null);
  const [notice, setNotice] = createSignal(null);
  const [busy, setBusy] = createSignal(false);
  const [allowFor, setAllowFor] = createSignal(null);
  const [allowScope, setAllowScope] = createSignal('sandbox');
  const [allowMinutes, setAllowMinutes] = createSignal(1440);

  const identity = () => session.identity() || {};
  const catalog = () => view()?.detectors || [];
  const effectiveMode = () => draft()?.mode ?? null;
  const isOwner = createMemo(
    () =>
      Boolean(identity().user_id)
      && String(owner() || '') === String(identity().user_id),
  );
  const isOperator = () => ['operator', 'admin'].includes(identity().role);
  const mayAllow = createMemo(() => canAllow(identity().role, isOwner()));
  const mayReveal = createMemo(() => canReveal(identity().role, isOwner(), effectiveMode()));
  // Changing this sandbox's own settings needs the same right as allowing one of
  // its values: an operator or an admin anywhere, a member on their own sandbox.
  const mayEdit = mayAllow;

  // The settings of this sandbox, with the detector catalog they refer to.
  createEffect(() => {
    const id = sandboxId();
    if (!id) return;
    loadSettings(id);
  });

  // The counters follow the window; the findings follow the filters.
  createEffect(() => {
    const id = sandboxId();
    const chosen = range();
    if (!id) return;
    loadSummary(id, chosen);
  });

  createEffect(() => {
    const id = sandboxId();
    const chosen = detector();
    const doing = actionFilter();
    if (!id) return;
    loadIncidents(id, { detector: chosen, action: doing });
  });

  // The owner is missing from the sandbox row the shell holds, so a member asks
  // the list once. An unknown owner hides the buttons; the server would refuse.
  createEffect(() => {
    const id = sandboxId();
    if (!id || isOperator()) return;
    resolveOwner(id);
  });

  async function loadSettings(id) {
    setError(null);
    try {
      const answer = await privacyApi.settings(id);
      setView(answer);
      setDraft(draftFrom(answer?.settings, answer?.detectors || []));
    } catch (failure) {
      setError(failure.message || 'The privacy settings could not be read.');
      setView(null);
      setDraft(null);
    }
  }

  async function loadSummary(id, chosen) {
    setSummaryError(null);
    try {
      setSummary(await privacyApi.summary({ sandbox_id: id, from: sinceFrom(chosen) }));
    } catch (failure) {
      setSummary(null);
      setSummaryError(failure.message || 'The counts could not be read.');
    }
  }

  async function loadIncidents(id, filters, cursor = null) {
    setListLoading(true);
    setListError(null);
    try {
      const answer = await privacyApi.incidents({
        sandbox_id: id,
        detector: filters.detector || undefined,
        action: filters.action || undefined,
        limit: PAGE,
        cursor: cursor || undefined,
      });
      const rows = asItems(answer);
      setItems(cursor ? [...items(), ...rows] : rows);
      setNextCursor(answer?.next_cursor || null);
    } catch (failure) {
      setListError(failure.message || 'The findings could not be read.');
      if (!cursor) {
        setItems([]);
        setNextCursor(null);
      }
    } finally {
      setListLoading(false);
    }
  }

  async function resolveOwner(id) {
    try {
      const page = await sandboxApi.list({ limit: 200 });
      const found = (page?.items || []).find((item) => item.id === id);
      setOwner(found?.owner_user_id ?? null);
    } catch {
      /* the buttons stay hidden */
    }
  }

  // Someone else's change arrives as an event; the tab reloads the three reads
  // so it never shows a mode or a finding that no longer exists.
  const stop = onControl(sandboxId, (event) => {
    if (event.what !== 'privacy' && event.what !== 'chat') return;
    const id = sandboxId();
    if (!id) return;
    loadSettings(id);
    loadSummary(id, range());
    loadIncidents(id, { detector: detector(), action: actionFilter() });
  });
  onCleanup(stop);

  function setMode(mode) {
    setDraft({ ...draft(), mode });
  }

  function toggleDetector(key, on) {
    const current = draft()?.detectors || [];
    setDraft({
      ...draft(),
      detectors: on
        ? [...new Set([...current, key])]
        : current.filter((candidate) => candidate !== key),
    });
  }

  function setAction(key, value) {
    setDraft({ ...draft(), actions: { ...draft().actions, [key]: value } });
  }

  // The action a detector carries: this sandbox's choice, else the catalog's
  // default. An unknown detector falls back to `block`, never to `allow`.
  function actionFor(key) {
    return draft()?.actions[key] || catalog().find((entry) => entry.key === key)?.default_action
      || 'block';
  }

  async function save() {
    const current = draft();
    if (!current) return;
    // An empty detector set means "every detector" on the server, so unchecking
    // the last box would look like switching detection off and would do the
    // opposite. Turning inspection off is what the mode "Off" is for.
    if (!current.detectors.length) {
      setError('Tick at least one detector. To switch inspection off, set the mode to Off.');
      return;
    }
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const keys = catalog().map((entry) => entry.key);
      const all = keys.length > 0 && keys.every((key) => current.detectors.includes(key));
      const body = {
        sandbox_id: sandboxId(),
        mode: current.mode,
        // An empty list means "every detector" on the server: sending it keeps
        // the sandbox on the catalog, so a detector added later still runs.
        detectors: all ? [] : current.detectors,
        actions: current.actions,
        block_cloud_egress: current.block_cloud_egress,
        retention_days: Number(current.retention_days),
      };
      const answer = await privacyApi.saveSettings(body);
      const saved = answer?.settings || body;
      setView({ settings: saved, detectors: answer?.detectors || catalog() });
      setDraft(draftFrom(saved, answer?.detectors || catalog()));
      setNotice('The settings for this sandbox are saved.');
      loadSummary(sandboxId(), range());
    } catch (failure) {
      setError(failure.message || 'The settings could not be saved.');
    } finally {
      setBusy(false);
    }
  }

  // Back to the environment default: the sandbox row is deleted, so a later
  // change of the environment policy applies here again.
  async function useEnvironmentDefault() {
    if (!window.confirm('Remove this sandbox\'s own privacy settings and follow the environment default?')) {
      return;
    }
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      // `api/privacy.js` has no wrapper for this DELETE yet, so the one call
      // names its path here. It moves into the module when that file is next
      // touched; nothing else in this tab calls the client directly.
      await request(`privacy/settings/${sandboxId()}`, { method: 'DELETE' });
      await loadSettings(sandboxId());
      setNotice('This sandbox follows the environment default again.');
    } catch (failure) {
      setError(failure.message || 'The override could not be removed.');
    } finally {
      setBusy(false);
    }
  }

  function openAllow(item) {
    setAllowScope('sandbox');
    setAllowMinutes(1440);
    setAllowFor(item);
  }

  async function confirmAllow() {
    const item = allowFor();
    setAllowFor(null);
    if (!item) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const minutes = allowMinutes();
      await privacyApi.allowIncident(item.id, {
        scope: allowScope(),
        ...(minutes === null ? {} : { minutes }),
      });
      setNotice(
        allowScope() === 'environment'
          ? 'This value is allowed everywhere in the environment.'
          : 'This value is allowed in this sandbox.',
      );
      loadIncidents(sandboxId(), { detector: detector(), action: actionFilter() });
    } catch (failure) {
      setError(failure.message || 'The value could not be allowed.');
    } finally {
      setBusy(false);
    }
  }

  // The component shows what this returns and keeps it nowhere else, so this tab
  // never holds a found value in its own state.
  async function reveal(item) {
    setError(null);
    setNotice(null);
    try {
      const answer = await privacyApi.reveal(item.id);
      return answer?.value ?? answer;
    } catch (failure) {
      setError(failure.message || 'The value could not be shown.');
      return null;
    }
  }

  return (
    <section class="privacy-tab">
      <div class="draft-head">
        <h2>
          Privacy <ModeBadge mode={effectiveMode()} />
        </h2>
        <Segmented
          value={range()}
          options={RANGES.map((entry) => ({ value: entry.value, label: entry.label }))}
          onChange={setRange}
        />
      </div>
      <p class="muted small">
        <Show when={effectiveMode()} fallback="The mode of this sandbox is loading…">
          {modeHelp(effectiveMode())}
        </Show>
      </p>

      <Show when={error()}>
        <p class="error small">{error()}</p>
      </Show>
      <Show when={notice()}>
        <p class="notice small">{notice()}</p>
      </Show>

      <Show when={summary()} fallback={
        <Show when={summaryError()} fallback={<p class="muted small">Reading the counts…</p>}>
          <p class="error small">{summaryError()}</p>
        </Show>
      }>
        <PrivacySummary summary={summary()} />
      </Show>

      <h3>Findings</h3>
      <div class="controls">
        <label class="field">
          <span>Detector</span>
          <select value={detector()} onChange={(event) => setDetector(event.currentTarget.value)}>
            <option value="">all detectors</option>
            <For each={catalog()}>
              {(entry) => <option value={entry.key}>{entry.label}</option>}
            </For>
          </select>
        </label>
        <label class="field">
          <span>Action</span>
          <select value={actionFilter()} onChange={(event) => setActionFilter(event.currentTarget.value)}>
            <option value="">every action</option>
            <For each={ACTIONS}>
              {(value) => <option value={value}>{value}</option>}
            </For>
          </select>
        </label>
      </div>

      <Show when={listError()}>
        <p class="error small">{listError()}</p>
      </Show>

      <Show
        when={items().length > 0}
        fallback={
          <Show when={!listLoading()} fallback={<p class="muted small">Reading the findings…</p>}>
            <Empty
              title="No finding recorded."
              hint="Nothing matches this filter yet, or the policy is off for this sandbox."
            />
          </Show>
        }
      >
        <PrivacyIncidentList
          items={items()}
          canReveal={mayReveal()}
          onAllow={mayAllow() ? openAllow : undefined}
          onReveal={mayReveal() ? reveal : undefined}
        />
      </Show>

      <Show when={nextCursor()}>
        <div class="actions">
          <button
            class="secondary tiny"
            disabled={listLoading()}
            onClick={() => loadIncidents(sandboxId(), { detector: detector(), action: actionFilter() }, nextCursor())}
          >
            {listLoading() ? 'Loading…' : 'Load more'}
          </button>
        </div>
      </Show>

      <h3>Settings for this sandbox</h3>
      <Show
        when={draft()}
        fallback={<p class="muted small">The settings are loading…</p>}
      >
        <p class="muted small">
          These settings apply to this sandbox only. Saving keeps the current retention and egress
          settings, so they stay what they are now even if the environment default changes later.
        </p>

        <label class="field">
          <span>Mode</span>
          <select
            value={draft().mode}
            disabled={!mayEdit() || busy()}
            onChange={(event) => setMode(event.currentTarget.value)}
          >
            <For each={MODES}>
              {(value) => <option value={value}>{modeLabel(value)}</option>}
            </For>
          </select>
          <small class="muted">{modeHelp(draft().mode)}</small>
        </label>

        <div class="table-scroll">
          <table class="dense">
            <thead>
              <tr>
                <th>Detector</th>
                <th class="narrow">On</th>
                <th>Action</th>
              </tr>
            </thead>
            <tbody>
              <For each={catalog()}>
                {(entry) => (
                  <tr>
                    <td>
                      <strong>{entry.label}</strong>
                      <div class="muted small mono">{entry.key}</div>
                    </td>
                    <td class="narrow">
                      <input
                        type="checkbox"
                        checked={draft().detectors.includes(entry.key)}
                        disabled={!mayEdit() || busy()}
                        onChange={(event) => toggleDetector(entry.key, event.currentTarget.checked)}
                      />
                    </td>
                    <td>
                      <select
                        value={actionFor(entry.key)}
                        disabled={!mayEdit() || busy() || !draft().detectors.includes(entry.key)}
                        onChange={(event) => setAction(entry.key, event.currentTarget.value)}
                      >
                        <For each={ACTIONS}>{(value) => <option value={value}>{value}</option>}</For>
                      </select>
                    </td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </div>
        <p class="muted small">
          "allow" is a deliberate weakening, and the server refuses it for a detector that reports
          a secret. The action shown is the one that applies: this sandbox's own choice, or else the
          detector's default.
        </p>

        <div class="actions">
          <button class="primary tiny" disabled={!mayEdit() || busy()} onClick={save}>
            {busy() ? 'Saving…' : 'Save'}
          </button>
          <button
            class="secondary tiny"
            disabled={!mayEdit() || busy()}
            onClick={useEnvironmentDefault}
            title="Delete this sandbox's settings so the environment default applies again"
          >
            Use the environment default
          </button>
        </div>
      </Show>

      <Show when={isOperator()}>
        <p class="muted small">
          The environment-wide policy, the allowlist and the export are on{' '}
          <strong>Content privacy</strong> in the Security menu; this tab changes this sandbox only.
        </p>
      </Show>

      <ConfirmDialog
        open={Boolean(allowFor())}
        title="Allow this value?"
        onClose={() => setAllowFor(null)}
        actions={[
          { label: 'Allow', tone: 'primary', onClick: confirmAllow },
          { label: 'Cancel', tone: 'secondary', onClick: () => setAllowFor(null) },
        ]}
      >
        <p class="small">
          The next time the same value is found, it is let through instead of being blocked or
          replaced. The value itself is never shown here.
        </p>
        <p class="small">Where?</p>
        <Segmented
          value={allowScope()}
          options={[
            { value: 'sandbox', label: 'this sandbox' },
            { value: 'environment', label: 'the whole environment' },
          ]}
          onChange={setAllowScope}
        />
        <p class="small">For how long?</p>
        <div class="controls">
          <For each={ALLOW_DURATIONS}>
            {(entry) => (
              <button
                type="button"
                class={'tiny ' + (allowMinutes() === entry.value ? 'primary' : 'secondary')}
                onClick={() => setAllowMinutes(entry.value)}
              >
                {entry.label}
              </button>
            )}
          </For>
        </div>
      </ConfirmDialog>
    </section>
  );
}
