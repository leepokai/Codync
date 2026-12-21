# Usage analytics

Product analytics in PostHog (US Cloud, project "Codync App", id 649427), on by default on
every device; *Share usage analytics* in Settings turns it off. It exists to spot bugs sooner
(failed or stopped turns per agent and platform) and to serve users better. The public promise
lives in `web/app/privacy/page.tsx`: keep it true. The info button beside the switch (terminal
UI: *About usage analytics…*) shows the same promise in the app, in one text per client
(desktop `views/settings/AnalyticsSheet.tsx`, `CodyncUI/AnalyticsSheet.swift`, Android
`AnalyticsSheet.kt`, `host/src/tui/view/analytics.rs`), and the Windows installer sums it up
(`apps/desktop/resources/installer.nsh`): change all five with the policy.

## Rules

- **Only feature use, never content.** No message text, prompts, code, file names, paths,
  bot names, credentials or agent output. Properties are counts, booleans and public
  catalog names (agent, model, connector catalog name; a custom connector is just `custom`).
  Errors are categories and code locations, never an error's message (see *Error tracking*).
- **Setting per device.** The computer's owner decides for that computer (host kv
  `analytics_enabled`, on unless `0`); each iPhone decides for itself (`UserDefaults`
  `analyticsEnabled`, on unless `false`; each Android phone in its `codync-analytics` preferences). Turning it off drops anything still queued. A
  device that said no to the earlier opt-in question stays off. `codync-host analytics on|off`
  sets the computer's choice from the command line: through the running host, or saved for its
  next start.
- **The Windows installer asks.** An install run by hand (not an update, not a silent `/S` one)
  shows what is shared, links the privacy policy and asks before anything is sent
  (`resources/installer.nsh`): *No* runs `codync-host analytics off`; *Yes* leaves the setting
  as it is (on for a new computer), so the first launch can still report `host_setup_failed`.
  Known gap: a reinstall answered *No* over an app that last saw analytics on can still report
  `host_setup_failed` (once per stage and reason) if the host never starts, or `host_install_slow` from the install
  before the host's first answer (the app's `host-prefs.json` copy is stale).
  Open source code signing (SignPath) requires this for a signed installer; the Mac and Linux
  packages have no install step that could ask.
- **Identity.** Every device gets a person profile. Signed in to a Codync account: the Clerk
  user id. Otherwise a random install id (the host id on a computer, a UUID on the iPhone).
  A device's first signed-in event sends `$identify` with `$anon_distinct_id` so earlier events
  join the account. Only once per device: PostHog refuses to merge an id into a second account
  (`cannot_merge_already_identified`), so a later account on that device starts its own profile.
- **Sessions.** Every event carries a `$session_id` (a UUIDv7) that changes after 30 minutes
  without events or 24 hours in all, as in PostHog's own SDKs, and on each launch of an app or
  start of the host (host `analytics/session.rs`, `AnalyticsSession` on the iPhone and Android),
  so an error's page shows the events that led up to it. Nothing is recorded for it beyond the
  events themselves. A crash reported on the next launch keeps the session it happened in, with
  the time it was reported.
- **Location, never the IP.** The project's GeoIP transformation turns the sender's IP into an
  approximate location (`$geoip_country_name`, `$geoip_city_name`, …), then the project's
  *Discard client IP data* drops the IP before storage.
- `env` is `main` or `dev`; filter dev out in PostHog. Debug host builds (`cargo test`, `cargo run`)
  send nothing: every e2e test starts a fresh host that would count as a new user. Test machines that run
  release builds (Dev and end-to-end cloud computers) start with `CODYNC_ANALYTICS_ENV=dev`: their events say
  `env: dev`, so no chart counts them, and the mark is stored, so a release the machine updates to keeps it
  (releases from before the mark, such as 2.24.0, don't know it). CI runs that start a release host set it too (the
  Windows installer's smoke test in `release-desktop.yml`: before 2.65.0 it showed as dozens of new production
  computers in Azure cities on every run). The iPhone's analytics client sends only from the app itself
  (`Analytics.sendsFrom`): a Kit test run's main bundle is Xcode's runner, whose version (16.0, 27.2) read as
  `app_version`.

## Adding a feature

Every new feature or module ships with its PostHog events in the same change, so a later bug
can be traced from the events around it:

- **Use**: an event when it is used. A host method gets it from `api::dispatch`
  (`analytics::observe_call` in `analytics/observe.rs`); an app-only action from its client
  (`track` on the desktop, the terminal UI and `codync-host` commands, added to `analytics::Reported`; the analytics client
  on the iPhone and Android, both alike).
- **Outcome**: how it ended, as `turn_finished` does: `outcome` (`done`, `failed`, …) and, for a
  failure, its category in `error`. Never the error's message. A call's refusal names its own category
  (`analytics::Refused`); any other failure of a call reported through `analytics::category` names what it ran into,
  `actor_gone`, `sqlite:<code>` or `serde` (2.65.0), else `other`.
- **Errors**: failures that should never happen go to *Error tracking* below (`host_error!` inside
  the host, which logs one and reports it under the same name; `reportError` from the desktop and
  terminal UI); crashes are already caught.
- **Display preferences send nothing.** A device's own look (Settings › Appearance: theme, text
  size, usage icons, agent logos, agent portrait; thinking details) has no outcome or failure to
  trace, so switching one is not an event. Settings › Chat's Show routine runs is the exception
  (`routine_runs_shown`): it hides lines from the chats rather than restyling them.
- The *Rules* above apply: feature use only, never content. List each new event and property in
  [analytics events](../reference/analytics-events.md), and check they arrive in PostHog
  (`env = dev`) during the change's e2e test. `tools/repo-lint.mjs` (`analytics-catalogue`) fails an event a sender
  names without a row there, a row nothing sends, and a desktop event that isn't an `analytics::Reported` variant
  (the host's `track` refuses it: the desktop's `plan_viewed` and `plan_tab_opened` never arrived before 2.65.0).

## Fixing a bug

Every bug fix leaves a way to see in PostHog whether the bug still happens in the versions after it:

- **A failure event that names the bug.** The fix keeps, or adds in the same change, a failure event
  (or an `outcome`/`error` category) that fires when this bug happens, distinct enough that its count
  is this bug and not a neighbour's. When the fix turns a failure into a handled case, give that case
  its own category (as `own_folder_save_failed` got `stage: unreadable`), so the handled path shows
  apart from the bug.
- **An insight on the *Bug fixes* dashboard** (id 2404829), named `Fixed in X.Y.Z: <the bug>`: that
  event, production only (`env = main`), users per day broken down by `app_version`, with the fix's
  commit in its description. The bug is gone when the fixed versions stop showing it; if they don't,
  reopen the issue.

For the thread retries in #606, use two *Bug fixes* insights with `env = main` and daily unique users
by `app_version`. Name them **Fixed in 2.63.0: Desktop retry copy lost after removal** for
`thread_send_reply_superseded_by_removal` filtered to `app = desktop`, and
**Fixed in 2.63.0: Terminal replay after a lost connection** for `thread_retry_blocked` filtered to
`app = tui`, `stage = send` and `reason = connection_unavailable`. Reference the retry fix
`20063e7cff0dabe1c0cfee74781d69c92a200135` in the insight descriptions.

For the queued thread edit race in #606, name the *Bug fixes* insight
**Fixed in 2.63.0: Queued edit left a second thread draft**. Count daily unique users (UTC) of
`thread_recall_settled_pending_send` in `env = main` by `app_version`. The event counts edits that
restored one draft and settled the matching unconfirmed send.
The description links the [Android](https://github.com/leepokai/Codync/commit/9dadda00373697d561df7e3d6142e735a09e86d8) and
[iPhone and terminal](https://github.com/leepokai/Codync/commit/2c47a3d48020ed119ae68edf7c2127b41a880679) fixes.

For queued edits across reconnects in #606, use **Fixed in 2.63.0: Queued thread edit lost on
reconnect** in *Bug fixes*. Count daily unique users (UTC) of `thread_recall_recovered_after_reconnect`
in `env = main`, broken down by `app` and `app_version`. It counts a successful reply that restores
or parks a draft after the accepted stream confirms its original computer, Host and thread.

For #606's iPhone Edit sends, name the *Bug fixes* insight
**Fixed in 2.63.0: Queued thread edit send stayed unconfirmed after reconnect**. Count daily unique
users (UTC) of `thread_edit_send_recovered_after_reconnect` with `env = main` and `$lib = codync-ios`, broken
down by `app_version`. A later accepted stream must confirm the attempted send in its original
thread and settle the local pending message. Count this once per settled send, not for a recovered
recall or an unverified reply. Include the fix commit in the insight description.

For #606's archive and saved-edit fixes, use daily unique users (UTC) in `env = main` on the
*Bug fixes* dashboard, broken down by `app_version` and by client for shared events.
Use the iPhone and Android fix commits in the insight descriptions.

| Insight | Event | When it counts |
| --- | --- | --- |
| Fixed in 2.63.0: Archived thread composer stayed locked | `archived_thread_composer_recovered` | The iPhone refreshes the exact archive row on its accepted connection and restores the draft target. |
| Fixed in 2.63.0: Unconfirmed edited messages disappeared on relaunch | `thread_edit_outbox_restored` | The app restores an edited send from its saved outbox. |
| Fixed in 2.63.0: Delivered edit appeared failed after relaunch | `thread_edit_outbox_receipt_recovered` on iPhone, `thread_edit_send_recovered_after_reconnect` on Android | The current accepted Host confirms the original send and its local retry copy is cleared. |
| Fixed in 2.63.0: A moved task hid its saved edit | `moved_thread_edit_opened` | On iPhone, Android and desktop, the user opens a saved edit from the replacement thread. |
| Fixed in 2.63.0: Refused Edit left a message sending | `thread_edit_older_host_settled_pending_send` | Android clears the held local send after an older Host refuses Edit and the matching receipt is still valid. |
| Fixed in 2.63.0: Resend kept returning a failed edit | `thread_edit_resend_after_failure` | An explicit iPhone or Android retry uses a new message ID after confirming the prior send failed. |

These events use standard analytics properties. The insights still need to be published to the project dashboard.

For #606's parked terminal drafts, name the insight **Fixed in 2.63.0: Restoring a backup hid a
parked thread draft**. Count daily unique users (UTC) of `tui_parked_thread_draft_retained_after_restore`
in `env = main` and `app = tui`, broken down by `app_version`. The event counts a confirmed restore
that kept at least one parked draft available.

For #606's restored Edit drafts, use **Fixed in 2.63.0: Restored thread edit could duplicate a send**
in *Bug fixes*. Count daily unique users (UTC) in `env = main` by `app` and `app_version` for
`restored_thread_draft_delivery_blocked` and `tui_restored_thread_draft_delivery_blocked`.
The terminal counts a confirmed earlier delivery. The other apps also report when the delivery check cannot complete.

For #606's routine preview, name the insight **Fixed in 2.63.0: Routine preview showed after an
unsuccessful run**. Count daily unique production users (UTC) of `routine_completion_preview_suppressed`
by `app_version`. For typed Start Work choices, use **Fixed in 2.63.0: Typed Start Work choice went
unapplied** with `plan_start_choice_unapplied` and break the same count down by `reason`.

For [the terminal Library restore in #606](https://github.com/leepokai/Codync/pull/606#discussion_r4918531046),
name the *Bug fixes* insight **Fixed in 2.63.0: Terminal Library kept a discarded title**. Count daily
unique users (UTC) of `tui_library_restore_detected` filtered to `env = main` and `app = tui`, broken
down by `app_version`. This counts restores caught only by a Library reply: the same host's new head
is below an accepted artifact revision but not below the prior stream or other RPC evidence.
It counts the handled case, not a title that remained stale after recovery.

For the Library reconnect correction, name the *Bug fixes* insight
**Fixed in 2.63.0: Library kept a title from the previous connection**. Count daily unique
users (UTC) of `library_title_revision_regressed` for `env = main`, broken down by `app` and
`app_version`. Reconnect catch-up or a fresh read counts when it first replaces an earlier connection's
cached title with a different title at a lower, nonzero artifact revision.
[Review in #606](https://github.com/leepokai/Codync/pull/606#discussion_r4920831719).

Name the *Bug fixes* insight **Fixed in 2.63.0: Loaded artifact could not be exported offline**.
Count daily unique users (UTC) of `artifact_offline_export_used` with `env = main`, broken down by
`app` and `app_version`. Desktop, Android, and the terminal record the event after a successful
export from a matching offline copy. [Review in #606](https://github.com/leepokai/Codync/pull/606#discussion_r4921904123)

## Where events come from

- **Host** (`host/src/analytics.rs`, `analytics/`): `api::dispatch` maps successful API calls to
  events (`analytics::observe_call`), so every client is covered once; a resent message (same
  `clientNonce`) is not counted again. Bot actors report `turn_finished`, `agent_fell_back` (a turn moved on to the bot's next
  agent: the agent and why, and `step`: `model` for another model on the same login, `login` for another login, see
  [agent fallbacks](agent-fallback.md)), `model_fell_back` (a conversation moved to another model on the same login:
  `from` and `to`, Claude Code's model family or the model's id), `handoff_carried` (what the agent taking over
  was told first, by size; `kind: move` after the user moved the bot to another folder), `agent_switched_by_user` (the user moved a bot's chat or a thread with a conversation to another
  agent or login profile: the agent, `loginProfile` when on one; a thread's switch also counts in `thread_model_switched`), `agent_retired` (an agent stopped between
  turns to give back its processes, or because it dropped Codync's MCP servers, and why; an idle stop also says what set
  its wait and how many minutes it was), `agent_idle_held` (an idle agent kept running, sessions and all, for something it runs detached, and what kind of program that is; once per process), `agent_registry_missing` (a host with no saved copy of the ACP registry couldn't download it, and when a later try did), `agent_build_installed` (a registry build, an archive or an npm or Python package, installed on its first start or failing to, and why), `opencode_logins_imported` (an OpenCode 1.x login handed to the registry
  2.x build standing in for it, or why it couldn't be) and `agent_server_started` (whether Antigravity started on
  `agy acp` or on its registry build, and why not `agy`; Kimi Code's start that skipped the archived Kimi CLI's `kimi`), the phone channel
  reports pairing and daily phone connections, and the host reports its own start. Each event
  carries its own `timestamp` and `uuid` (a resent batch counts once) and the computer's key
  (`computer`, a hash of its id); batches go to `/batch/` every 30 s and once more when the
  host stops.
- **Desktop and terminal UI** report app-level events (opening, onboarding, sign-in, screens,
  the star ask, links) through the loopback-only `track` method, which accepts only the
  catalog's events and properties. `codync-host` commands report theirs the same way with `app` =
  `cli`, not counted when the host isn't running. The desktop app queues chat-window events and buffered Island
  hide discards in memory and retries them through the local host. The Island queue stops collecting at a known
  opt-out, clears pending reports and cancels its outstanding request when the local host says sharing is off.
  A request the host has already received is still subject to the host's own setting. Temporary failures retry
  on recovery; refused events (for example, an event an older host doesn't know) are dropped. Other main-process
  `track` reports are best effort.
  When the app can't get a working host at all, its main process reports `host_setup_failed` straight to
  PostHog, only while the host's last answer said sharing is on (or on a first install, before
  the host stored any setting), and `host_setup_recovered` at the host's next `hello`, as the same
  person; `host_install_slow` the same way when an install worked but took a minute or more. It sends them as the host's install id (`hello`'s `hostId`, kept in `host-prefs.json`),
  so they join the host's own events, or the app's own id before any host answered. It turns
  sharing on or off with `setAnalytics`; `hello` carries `analytics: true | false`.
- **iPhone** (`CodyncKit` analytics client, no SDK) and **Android** (`Analytics.kt`, its port)
  send their own app-level events straight to PostHog. Widgets and the notification extension
  never send. The iPhone's share extension has neither the install ID nor the Settings switch, so
  it leaves its `share_sent` in the App Group (`Analytics.queueShare`) and the app sends it on its
  next trip to the foreground.
- **The Codync cloud** (Cloudflare Worker, `cloud/src/analytics.ts`) reports only what no device can see: asking
  the provider to wake a sleeping Codync Cloud computer and how long until its host was back. It
  follows that computer's own switch: the host tells the cloud as soon as it turns
  (`POST /v1/host/analytics`, `remote::managed::share_analytics`) and again with every sleep
  request (`POST /v1/host/sleep` `analytics`, which covers a change the cloud couldn't hear); the
  cloud keeps it on the machine (`cloud_machines.analytics`) and sends nothing until a host has said
  yes. Events are linked to the computer's account, carry no location (`$geoip_disable`) and the
  same `computer` key as its host's; `env` is `dev` on the dev cloud (`ANALYTICS_ENV`), and nothing
  is sent where `POSTHOG_HOST` is unset (local runs).
- **codync.dev** counts page views, time on page, scrolling, load speed and clicks on download
  and outbound links without cookies, through its own `/e` path ([website](../reference/analytics-events.md#website)).

Every event, its sender and its properties: [analytics events](../reference/analytics-events.md).

## Error tracking

Crashes and uncaught errors go to PostHog Error Tracking as `$exception` events with the same
switch, identity and common properties as everything else, plus `process`. No SDK: each client
builds PostHog frames itself (oldest first, the failing one last): generic `custom` frames, or
`apple` frames on the iPhone.

- **Host** (`host/src/analytics/errors.rs`): its own panics (a panic hook queues them for the
  analytics task), failures it got past that should never happen (`host_error!`: type
  `HostError`, mechanism `handled`, what failed as a literal written in the code and the place that
  noticed it, and with the error (`host_error!(hub, "…", error: &e)`) a fixed `cause` property: `sqlite:<code>`
  (SQLite's primary result code: `busy`, `full`, `ioerr`, `readonly`, `error`…), `actor_gone` (the bot's actor
  wasn't running), `serde` or `other`, never the error's text (2.65.0); once per place and cause while the host
  runs; so far the [work](work.md) box: one that won't save, a thread that is gone, a result that can't be handed
  on), and `reportError`,
  loopback only, for the computer's apps. Process `host`.
- **Terminal UI**: its panics, through `reportError` from the panic hook. Process `tui`.
- **Desktop** (`apps/desktop/src/main/error-reports.ts`, `shared/error-report.ts`): uncaught
  errors and rejections in the main process and every window, errors a view threw while
  rendering (mechanism `react`: the chat and pairing windows show *Something went wrong* with
  *Try again* instead of going blank), and windows or helpers that crashed (`RendererGone`,
  `GPUGone`, … with Electron's reason, the helper's name and its exit code, in hex on Windows:
  `crashed · network.mojom.NetworkService · exit 0xC0000005`) and system notifications the system failed to show
  (`NotificationFailed`, `main/notifications.ts`: the step Electron names and its HRESULT,
  `Toast failed 0x803E0207`, once per run and value), through `reportError`. A toast Windows
  settings turned off (`0x803E0111`, `0x803E0114`) is a setting, not a fault: it goes out as
  `notifications_blocked` (once per run and HRESULT) and Settings says Windows notifications are off.
  A host call that failed reports as `HostError` with its method and status
  (`sendMessage · status 403`), never its message. A window whose page crashed loads
  it again (`renderer-recovery.ts`), at most twice in a row before it has stayed up a minute, and
  says what came of it (`window_recovery`). Not
  reported: error events that carry no error (the ResizeObserver loop notice), and helpers that
  exited normally or were ended from outside (`clean-exit`, `killed`: logout, shutdown, an update),
  a GPU process that couldn't launch (the app goes on with software rendering) or crashed with
  exit 34 (Chromium starting it again after the graphics driver lost its context), and utility
  helpers (the network service) that ended after the app began to quit.
  Processes `desktop-main`, `desktop-renderer`. The renderer is built unminified so function
  names stay readable.
- **iPhone** (`CodyncKit` `CrashReports`): MetricKit's crash diagnostics, delivered on the next
  launch, straight to PostHog with the version that crashed and the session it ended. Its hang
  diagnostics (a main thread that stopped answering, like the folder picker's endless relayout in
  2.57.2) come as soon as the hang ends and go as type `AppHang`, level `error`, with the stuck
  thread's frames and `hang_seconds`, in the session they happened in. Frames are
  code addresses with the binaries they ran in (`$debug_images`: each binary's UUID and load
  address). A crash whose stack can't be read says why in `stack_problem`
  (`no callStacks`, `no frames`, `attributed thread has no frames` when another thread stands in, or
  where decoding stopped, as MetricKit's key names: `unreadable: callStacks.0.callStackRootFrames.0.subFrames: type mismatch`).
  PostHog symbolicates them with the release's dSYMs, which the *iOS dSYMs* workflow
  uploads from its Xcode Cloud archive after *Submit iOS* (`tools/upload-dsyms.py`, secret
  `POSTHOG_CLI_API_KEY`: a personal API key with *error tracking write* on this project). A frame
  it can't resolve, such as the system's, shows `binary + offset`. Process `ios`. Reading one,
  older versions and fixes: [iPhone crash tracing](../guides/iphone-crash-tracing.md).
- **Android** (`CrashReports.kt`): an uncaught exception is written down as it happens and sent
  on the next launch: its type and frames (class, method, file name, line), never the message. An
  ANR the system ended the app for since the last launch (Android 11+, `ApplicationExitInfo`) is
  sent on the next one as type `AppHang`, level `error`, without frames, with the version that hung.
  Process `android`.

What leaves the device: the error's type (`Panic`, `TypeError`, `EXC_BAD_ACCESS`), how it was
caught, function names, and file names and line numbers inside Codync's code (on the iPhone,
code addresses and binary UUIDs instead); an absolute path keeps only its file name. Never the
error's message: only a panic message or a handled failure's name written as a literal in the
code, the fixed start of a runtime panic whose rest carries data (`OS can't spawn worker thread`,
`index out of bounds`) with the number of an OS error at its end (`(os error 1455)`, not its text), an Electron crash reason, helper name and exit code, the failed
step and HRESULT of a Windows notification, or a signal name. Release host builds are
stripped, so a host panic is its location only.

Alerts email the owner, from insights on the *Codync users* dashboard (production only): *Any
crash or error in a day* (`$exception` > 0, checked daily), *Failed agent turns over 15 in an
hour* (`turn_finished` with `outcome = failed`, checked hourly; a normal hour has a few) and
*Background work lost by the computer in a day* (`work_finished` with `error` `dispatch`, `lost` or
`restart` > 0, checked daily: none of these is the user's setup). A turn
that only needs the user to sign in or install the agent reports `needs_setup` and isn't counted;
older hosts still report it as `failed` with `error` `sign_in`/`not_installed`. Error
tracking's own issue alerts (new, reopened, spiking) need a Slack or Discord destination.

Errors traced to a root cause are written up in [investigations](../README.md#investigations);
ways to record more detail are proposed in [error tracking detail](../plans/error-tracking-detail.md).

## Metrics

Shared filters: `env = 'main'`, internal accounts excluded, UTC days. A *user* is a PostHog
person: the account when signed in, otherwise one install, so an anonymous iPhone and an
anonymous computer are two users until both sign in. Messages are recorded by the computer,
so an anonymous iPhone's chats count for its computer. To count people rather than devices,
join an iPhone's `computer_paired` to the computer's events on `computer` in SQL.

| Metric | Definition |
|---|---|
| Active user (DAU/WAU/MAU) | Sent ≥1 `message_sent` in the period. Any event at all counts as *present*, not active (`app_opened` on the iPhone fires on every return to the foreground). |
| Present (frequency) | Days in the period with `app_opened`, `window_opened` or `phone_connected` (stickiness). A computer whose only events are `turn_finished`/`routine_run` ran unattended. |
| New user | First event of any kind in the period. A new computer also sends `host_started` with `first_run`. |
| Onboarded | Desktop: `onboarding_completed`. Phones: `computer_paired` (or `onboarding_completed` with `via = skipped`, which is not onboarded). Funnels: [analytics events](../reference/analytics-events.md#funnels). |
| Star rate | `star_prompt_answered` with `starred` ÷ all `star_prompt_answered`, per `ask`. |
| Ko-fi rate | `kofi_invite_answered` with `opened` ÷ `kofi_invite_shown`, per `app` and `ask` (the terminal UI sends only `kofi_invite_shown`: its link opens in the terminal). |
| Activated | Sent ≥1 message from a phone (`message_sent`, `client = remote`) within 7 days of first seen. In the first week of data, 4 of 5 such users came back after 24 h and none of the 6 computer-only ones did. |
| Successful turn rate | `turn_finished` with `outcome = done` ÷ all `turn_finished` with `source = user`, per agent and per `$os`. |
| Frustration rate | (`turn_stopped` + `session_reset`) ÷ `message_sent`, per `$os`. |
| Retained (D1, D7) | Active again on day 1 / any of days 7–13 after their first active day (PostHog retention, `message_sent` both ways). |
| Power user | Active on ≥4 of the last 7 days (stickiness). |
| Feature adoption | Share of WAU with ≥1 of: `voice_call_finished`, `remote_screen_opened`, `connector_installed`, `routine_saved`, `bot_created` with `kind = group`. |
| Up to date | Share of computers active in the period whose last `app_version` is the latest release. |

## Turning it off

No client asks: sharing starts with the first launch. Every client has the same switch,
*Share usage analytics* (iPhone, Android and desktop Settings, terminal UI `^k`). The App
Store privacy label declares *Product Interaction* and *Coarse Location*, linked to the user, not used
for tracking (the same two in `apps/ios/Resources/PrivacyInfo.xcprivacy`).
