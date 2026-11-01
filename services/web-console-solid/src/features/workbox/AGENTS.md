# features/workbox

The end-user view of one sandbox (`/box/<id>`) and the list of the user's own
sandboxes (`/my`): the switches for the agents' sign-in, the proxy mode and the
evaluation windows, plus live chats, the topology and the shared terminals.

## Files

| File | What it shows |
|---|---|
| `WorkboxPage.jsx` | the whole view for one sandbox: header, cards, panels |
| `MyBoxesPage.jsx` | the sandboxes of the signed-in user |
| `useWorkbox.js` | `useWorkbox` (sandbox row + control summary, polling and events) and `useMyBoxes` (the list plus the cheap overview); `splitByOwner` for "Mine" |
| `AgentsCard.jsx` | one row per agent: subscription ↔ gateway, sessions, restart; below the rows the per-sandbox switch that routes subscription traffic through the accounting proxy |
| `agents.js` | its pure logic: agent labels, the busy sentence of the switch dialog, the login line |
| `NetworkCard.jsx` | the four proxy modes and the evaluation windows |
| `AllowAllBanner.jsx` | the loud banner while everything is allowed |
| `network.js` | the proxy modes, durations and banner sentence (including the honest OpenShell note that a never-reached host opens after its first attempt); pure, tested with `node --test network.test.js` |
| `SessionsPanel.jsx` | all shared terminal tabs and the desktop |
| `TerminalPopout.jsx`, `DesktopPopout.jsx` | the pop-out windows without a sidebar |
| `SessionsPanel.jsx` | all shared terminal tabs ("Connected now" from `control.presence`, then terminals and desktop behind two tabs) |
| `sessions.js`, `sessions.test.js` | pure logic of the shared tabs: `mergeTabs` (my list + everybody's, each tab once), `sshCommand`, `puttyHint`; tested with `node --test sessions.test.js` |
| `TerminalPopout.jsx`, `DesktopPopout.jsx` | the pop-out windows without a sidebar: one tab with its viewers, or the desktop, each filling the window |
| `LiveChatsPanel.jsx` | the agents' conversation, live |
| `livechats.js` | turns a recorded call into a turn, groups turns by session, shortens text (pure, tested by `livechats.test.js`) |
| `TopologyPanel.jsx` | the live topology of the sandbox |
| `ModelsCard.jsx` | the models the sandbox may use, with warm-up |
| `models.js`, `models.test.js` | the card's logic: readiness badges, scope labels, who may manage |
| `PrivacyCard.jsx` | what the privacy layer did for this sandbox: the mode badge, the last 24 h as blocked / replaced / forwarded, the newest five findings with allow and show-once, and "Show all" into the Admin Center's Privacy tab (`/sandboxes/<id>#privacy`) |
| `privacyCard.js`, `privacyCard.test.js` | the logic both privacy views share: `modeHelp`, `modeLabel`, `modeTone`, `countsFromSummary`, `canAllow`, `canReveal`; pure, tested with `node --test privacyCard.test.js` |
| `MoveDialog.jsx` | preflight and progress of a move to another node |
| `move.js` | the nine move steps, their state map from events and polls, the node order |
| `useLive.js` | one subscription to the state stream, filtered per sandbox |

## Rules

This feature may import components from `features/sandboxes/` (`TerminalTab`,
`DesktopTab`, `StackTopology`, `chats.js`). That is an explicit exception to the
one rule in `../AGENTS.md` ("a feature may not import from another feature"),
because a second terminal and a second desktop would be a second truth.

Every panel receives its data as props or loads it through `api/`, never by
reaching into another feature's state.

The vocabulary travels the other way once: `features/sandboxes/PoliciesTab.jsx`
imports the mode labels from `network.js`, so an administrator and a user read
the same words for the same mode. That module is data and pure functions only —
no state, no API call.
`privacyCard.js` is the same arrangement for privacy: the Admin Center's
`PrivacyTab.jsx` takes the mode labels, the mode sentences and the allow/reveal
rule from here, so the tab and this card cannot disagree about what "observe"
means or who may allow a value. It is pure, and `useLive.js` (already shared with
a terminal) gives the tab the same one event stream.
`sessions.js` is the reverse of the exception above: `features/sandboxes/` takes
that one module from here, because the tab strip in the Admin Center and in the
Workbox is the same list. It is pure logic — no JSX, no state, no API call — so
it cannot become a second truth. The same holds for `useLive.js`, which a
terminal imports for its presence events so a page keeps one event stream.
