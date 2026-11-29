# Analytics events

Every event Codync records, who sends it and what it carries. The rules (feature use only,
never content; one switch per device; identity) are in [usage analytics](../features/analytics.md).
A property is a count, a boolean, a public catalog name or one of the values listed here; a
value outside the list is `other`. Add an event here in the same change that sends it.

Common properties on every event from the apps and the host: `env`, `app_version`, `$os`, `$lib`, `$session_id`.
Events from the Codync cloud (`codync-cloud`) carry `env`, `$lib`, `provider` and the computer's `computer` key
instead (no `app_version`, `$os` or `$session_id`).

## Senders

| `$lib` | Sender | Path |
|---|---|---|
| `codync-host` | The host, for every client's API calls, its own start, phone pairing and connections, and the events the desktop app and terminal UI report through `track` | `host/src/analytics.rs`, `host/src/analytics/` |
| `codync-ios` | The iPhone app | `apps/ios/Kit/Sources/CodyncKit/Analytics/` (`AnalyticsEvent.swift`), `CodyncUI/AnalyticsTracking.swift` |
| `codync-android` | The Android app | `apps/android/.../Analytics.kt`, `AnalyticsEvent.kt` |
| `codync-desktop` | The desktop app's main process, only for host setup failures (no host to report through) | `apps/desktop/src/main/analytics.ts` |
| `codync-cloud` | The Codync cloud (Worker), only for waking a Codync Cloud computer, and only while that computer's own host last said analytics are on | `cloud/src/analytics.ts`, `cloud/src/relay-wake.ts` |
| `web` | codync.dev, cookieless | `web/app/analytics.tsx` |

Host events also carry `computer` (the computer's key) and `arch`. Host events from API calls
carry `client`: `local` (desktop app, terminal UI, CLI) or `remote` (a phone), and for
`remote` the phone's `platform` (`ios`, `android`, `macos`).

## `track`: what the desktop app and terminal UI report

`POST /api/track` (loopback only) takes `{"event": "<name>", ...properties}`. The host accepts
only the events and properties below (`analytics::Reported`, a typed enum) and drops anything
else, so a client can't send content by mistake. Every reported event carries `app`
(`desktop`/`tui`/`cli`, `desktop` when missing). The desktop app keeps what it reports before the
host answers and sends it once the host is up.

## Onboarding and conversion

| Event | Sent by | When | Properties |
|---|---|---|---|
| `app_opened` | host `track` (desktop, TUI), iOS, Android | Desktop: each launch, once the host answers. TUI: each start. Phones: each return to the foreground. | desktop `at_login` (opened by the login item); phones `notifications` (`allowed`/`denied`/`not_asked`), `widgets` (count on the Home Screen) |
| `window_opened` | host `track` (desktop) | The chat window is shown after being hidden (tray, dock, shortcut, second launch). A long-running menu bar app opens it many times per launch. | — |
| `window_recovery` | host `track` (desktop) | A window's page crashed (`RendererGone` in error tracking): it loaded again, or crashed too often and stays down | `outcome` (`reloaded`/`gave_up`) |
| `ssh_step_after_disconnect` | host `track` (desktop) | An SSH computer was disconnected (or edited) while connecting, and the ended attempt reached a step it no longer shows; the row stays on what the disconnect set instead of sticking on that step | — |
| `host_started` | host | Each start of the host process | `first_run` (the first start of a new install; `open_store` marks a new host id with an empty `analytics_version`), `updated_from` (the previous version, when it changed), `service` (started by launchd, systemd or the Windows runner: `XPC_SERVICE_NAME`, `SYSTEMD_EXEC_PID`, `CODYNC_SERVICE`), `loopback` (listening on this computer only: `install --bind 127.0.0.1`) |
| `host_restarted_stuck` | host | At start, when the watchdog aborted the last host process because its runtime stopped answering for 5 minutes, and the service started this one ([watchdog](../features/work.md#watchdog)) | — |
| `host_setup_failed` | desktop main | The desktop app couldn't get a working host | `stage` (`missing_binary`/`install`/`verify`/`not_responding`/`environment`) |
| `onboarding_step_viewed` | iOS, Android | An onboarding screen appears. `welcome` is also the sign-in screen, so it's sent again after each sign-out: count persons, or the first one per person, for first runs | `step` (`welcome`/`choose`/`install`/`scan`/`cloud`; `choose`: the account has computers, ask one or pair a new one; `cloud`: waiting for a cloud computer started from setup) |
| `onboarding_completed` | host `track` (desktop), iOS, Android | Once per setup. Desktop: the first run's welcome is finished (by signing in, in a build with accounts). Phones: the first-run screens are finished and the tabs appear (a computer reached, or skipped). | desktop `signed_in`; phones `via` (`paired`: by its code; `account`: approved after asking; `cloud`: a cloud computer started from setup; `skipped`) |
| `computer_access_finished` | host `track` (desktop) | The *Computer access* step is left | `ready` (screen recording and control granted), `onboarding` |
| `sign_in_started` | host `track` (desktop), iOS, Android | A sign-in button is pressed | `provider` (`apple`/`google`/`github`/`hosted`) |
| `sign_in_failed` | host `track` (desktop), iOS, Android | Sign-in ended without an account | `provider`, `reason` (`cancelled`/`timeout`/`verification`/`error`) |
| `signed_in` | host `track` (desktop), iOS, Android | Signed in to a Codync account | `provider` |
| `signed_out` | host `track` (desktop), iOS, Android | Signed out | — |
| `signed_out_pairings_moved` | iOS, Android | At sign-in, computers paired while signed out (before sign-in was required) moved into the account | `computers` (count), `keys` (`moved`: this phone's keys went along, nothing to scan; `rescan`: the account already had its own key on this phone, so they need a new scan) |
| `continued_without_account` | host `track` (desktop), iOS, Android | **Continue without an account** on the welcome screen | — |
| `add_to_account_asked` | iOS, Android | **Add to account** on a computer in no account | — |
| `add_to_account_completed` | iOS, Android | That ended with the computer in the account | — |
| `add_to_account_failed` | iOS, Android | That ended without the computer joining | `reason` (`declined`/`certificate`/`unreachable`/`other`) |
| `join_from_phone_answered` | host (`joinAccount`) | The computer answered a paired phone's **Add to account** | `outcome` (`approved`/`declined`) |
| `discovery_failed` | host | A computer in no account couldn't advertise on the local network, reported once per host run | `stage` (`start`/`update`) |
| `join_offer_answered` | host `track` (desktop) | The ask to add a computer to the signed-in account ended | `outcome` (`added`/`kept_out`/`failed`) |
| `cloud_key_saved` | iOS, Android, host `track` (desktop) | The user gave Codync Cloud the key to their own account with a cloud provider (never the key or its hint) | `outcome` (`saved`; `refused`: the cloud or the provider turned it down and the app said what to fix; `failed`: anything else), `provider` (the cloud's id for it: `boat`/`instabox`; the host reads one it doesn't know yet as `other`) |
| `cloud_computer_created` | iOS, Android, host `track` (desktop) | The user created a Codync Cloud computer from *New cloud computer* | `outcome` (`created`; `refused`: the cloud said no with what to fix (the account's limit, or the provider turned down the key or the plan); `failed`: anything else), `provider` (`boat`/`instabox`; the host reads one it doesn't know yet as `other`) |
| `cloud_offer_opened` | iOS, Android, host `track` (desktop) | The user opened a cloud provider's free plan (*Get a free sandbox*) from *Connect {provider}* in *New cloud computer* or from its API key sheet | `provider` (`instabox`; the host reads one it doesn't know yet as `other`) |
| `cloud_keeper_checked` | host (a Codync Cloud computer, once per start; on its first boot, once its claim lands) | The host checked the keeper that holds this cloud computer's secrets | `state` (`unlocked`; `locked`: still waiting for its key from the cloud; `missing`: no keeper on this machine), `sudo` (whether the agents' user could still use sudo, which would leave the secrets unprotected) |
| `cloud_computer_renamed` | iOS, Android, host `track` (desktop) | The user renamed a Codync Cloud computer (never the name) | `outcome` (`renamed`/`failed`) |
| `cloud_computer_deleted` | iOS, Android, host `track` (desktop) | The user deleted a Codync Cloud computer | `outcome` (`deleted`; `refused`: the cloud said no, `409`; `failed`), `provider` |
| `cloud_key_removed` | iOS, Android, host `track` (desktop) | The user removed their key for a cloud provider | `outcome` (`removed`; `refused`: a computer still runs on that provider, `409`; `failed`), `provider` |
| `cloud_snapshots_deleted` | iOS, Android, host `track` (desktop) | The user deleted a Codync Cloud computer's snapshots | `outcome` (`deleted`; `refused`: it sleeps, `409`; `failed`), `provider` |
| `cloud_sleep_asked` | host (a Codync Cloud computer) | Its host, idle long enough, asked the cloud to put it to sleep; sent at once when it goes to sleep | `outcome` (`asleep`; `update`: the cloud named a release to install instead; `in_use`: a device connected meanwhile; `failed`), `routine` (it asked to wake for a routine) |
| `cloud_computer_woken` | cloud (`codync-cloud`) | The cloud asked the provider to start a sleeping Codync Cloud computer | `outcome` (`started`; `restored`: from its backup; `refused`: the owner has to fix something, such as the key or the provider's billing; `failed`: a provider error, retried), `provider`, `cause` (`device`: a device connected; `message`: a mailbox message or routine webhook; `access`: an access request; `routine`: the time its host asked to wake for a routine; `retry`: a retried wake) |
| `cloud_computer_awake` | cloud (`codync-cloud`) | A woken Codync Cloud computer's host is back on its relay | `seconds` (since the first wake attempt, to a tenth), `attempts` (provider wakes it took), `provider` |
| `kofi_invite_shown` | host `track` (desktop, TUI) | A Ko-fi invitation sheet appeared on this device, at 3, 30 or 90 active days (the phones don't show it: store rules on external tip links) | `ask` (1–3; older clients leave it out) |
| `kofi_invite_answered` | host `track` (desktop) | A Ko-fi invitation was opened, which ends them on this device, or put off with *Not now* (the terminal UI only shows the link) | `ask`, `opened` |
| `desktop_notifications_set` | host `track` (desktop) | System notifications were turned on or off in Settings → General ([desktop notifications](../design/push-and-live-activity.md#desktop-app)) | `on` |
| `desktop_notification_opened` | host `track` (desktop) | A system notification was clicked, opening its chat | `kind` (`done`/`needs_input`/`failed`) |
| `whats_new_shown` | host `track` (desktop, TUI), iOS, Android | The What's new window is on screen after an update to a release with an announcement ([What's new](../features/whats-new.md)); `app_version` says which | — |
| `panel_split` | host `track` (desktop) | The details panel was split into two panes, or joined back | `on` |
| `panel_maximized` | host `track` (desktop) | The details panel took the conversation's place, or was restored | `on` |
| `preview_opened` | host `track` (desktop) | A page was opened in the details panel's Browser tab | `from` (`address`: typed; `dev_server`: one of the bot's dev servers) |
| `list_layout_changed` | host `track` (desktop), iOS, Android | Group by folder, Group by bot, Group by computer, Sort by status or Sort by last active was switched on a list (on the phones, in the Bots or Threads tab's filter menu) | `list` (`bots`, `threads`), `option` (`folder`, `bot`, `computer`, `status`, `activity`), `on` |
| `computer_found_on_network` | iOS, Android | A phone reached a computer in no account at an address it found on the local network | — |
| `pairing_code_created` | host (`pairing`) | A pairing QR code is made (desktop, terminal UI, `codync-host pair`), including each new one an open pairing screen makes when its code expires: count persons, not events | `client` |
| `pairing_failed` | iOS, Android | A pairing attempt fails | `reason` (`not_pairing_link`/`outdated_host`/`invalid`/`expired`/`unauthorized`/`unreachable`/`timeout`/`upgrade_required`/`other`) |
| `computer_paired` | iOS, Android | The phone reached a computer | `via` (`qr`: scanned or pasted on the scan screen; `link`: a pairing link opened from outside; `account`), `computer` |
| `device_paired` | host | A phone was added: a pairing code redeemed or an account request approved | `via` (`qr`/`account`), `platform`, `automatic` (approved without a tap), `account` (`joined`: in the computer's account, or the computer joined the phone's; `phone_only`: signed in, the computer stayed out; `signed_out`) |
| `access_requested` | iOS, Android | The phone asks an account computer for access | — |
| `access_request_failed` | iOS, Android | The request ended without access | `reason` (`denied`/`expired`/`cancelled`) |
| `access_request_denied` | host (`decideAccessRequest`) | The computer's owner denied a phone | `client` |
| `device_revoked` | host (`revokeDevice`) | A phone's access was removed | `client` |
| `phone_connected` | host | A paired phone connects, at most once per phone per UTC day | `platform`, `route` (`direct`/`relay`: how that first connection of the day came in) |
| `notifications_answered` | iOS, Android | The system notification prompt was answered | `granted`, `source` (`settings`/`widgets`/`automatic`) |
| `notification_opened` | iOS, Android | A Codync notification was tapped | `kind` (`done`/`needs_input`/`failed`) |
| `setup_terminal_used` | iOS, Android | A tap on an agent setup terminal's sign-in keys | `action` (`copy_link`: the sign-in link it printed was copied; `paste`: the clipboard was typed into it) |
| `setup_terminal_failed` | iOS, Android | An agent setup terminal gave up | `reason` (`start`: it didn't start; `reconnect`: it couldn't reattach while the computer was reachable; `gone`: the computer no longer has it; `input` (Android): its typing wasn't confirmed) |
| `icon_badge_failed` | iOS | iOS refused the app icon's unread count, at most once per launch. Android has no such call: its launcher badge follows the alerts | `reason` (`not_allowed`/`other`) |
| `star_prompt_answered` | host `track` (desktop) | The GitHub star setup invitation or the fifth-prompt invitation was answered or closed | `ask` (`first`/`second`), `starred` |
| `link_opened` | host `track` (desktop), iOS, Android | An outbound link was opened (`install_command`: an install command copied; `install_link`: the phone's website link copied; `whats_new_film`: a What's new highlight's full video; `docs`: the desktop's Help & documentation, and on desktop, iPhone and Android the information button under a bot's folder in Settings > Workspace, which opens the manual's working-folders page) | `link` (`github`/`docs`/`issues`/`discord`/`app_store`/`demo`/`tailscale`/`privacy`/`support`/`install_command`/`install_link`/`product_hunt`/`whats_new_film`) |

## Using Codync

| Event | Sent by | When | Properties |
|---|---|---|---|
| `screen_viewed` | host `track` (desktop, TUI), iOS, Android | A screen, sheet or tab is shown | `screen` (see *Screens*) |
| `image_preview_opened` | host `track` (desktop), iOS, Android | A picture in a chat or the Library opens full size | — |
| `image_preview_action` | host `track` (desktop), iOS, Android | Something is done to a picture: zoomed in the full-size viewer (at most one `zoom` per opening), copied, or downloaded in the viewer (`download` is reported when it ends; a cancel reports nothing; a `copy_image` overtaken by a newer one before it finished reports nothing) | `action` (`zoom`/`copy_image`/`copy_name`/`download`), `from` (`viewer`: done inside the full-size viewer; `menu`: Copy image or Copy name from a picture's menu in a chat or the Library), `outcome` (`done`/`failed`), when failed `error` (`unavailable`: the picture's bytes weren't there; `convert`: it couldn't be turned into an image for the clipboard; `clipboard`: the clipboard refused it; `transfer`: a download broke); never the picture or its name |
| `conversation_find_opened` | host `track` (desktop, TUI), iOS, Android | The find bar opens in a conversation (desktop ⌘F, the phones' magnifying glass, the terminal's `/` or ^f) | — |
| `conversation_find_searched` | host `track` (desktop, TUI), iOS, Android | A search in the find bar settles, at most once per searched text: typing paused (desktop and phones), a step to another match, or the bar closing (phones and terminal) | `found` (whether anything matched; never the text searched for) |
| `quote_opened` | host `track` (desktop, TUI), iOS, Android | A quote at the top of a message (a reply's, or a bot's `reply_to`) is tapped, clicked or (terminal) opened with `q` to bring the quoted message into view | `found` (whether that message was among the loaded ones; never its id or text) |
| `computer_heading_tapped` | iOS, Android | A tap on a computer's heading in the bot list (shown with several computers) | `target` (`fold`: the heading or its chevron folded or unfolded the computer's bots; `workflows`, `extensions`: its buttons, iPhone only for `workflows`). *Bug fixes* insight for the chevron's right half opening Workflows (fixed in 2.55.0): iOS `fold` vs `workflows` users per app version, a regression showing as a version whose `workflows` share jumps |
| `bot_created` | host | `createBot` | `kind` (`bot`/`group`), `agent`, `model` or `members` (count) |
| `bots_imported` | host | `importBots` (bots it makes send no `bot_created`) | `source` (`grok-bot`/`openbot`/`other`), `bots`, `groups` (counts) |
| `bot_updated` | host | `updateBot` | `fields`: the settings that changed, as the bot config's own camelCase keys (`model`, `permission`, `pinned`, `section`, `modelOptions`, `fastMode`, …), never their values; when the edit changes `compaction`, also `compaction`: the kind picked (`early`/`nearLimit`/`off`/`tokens`, never the size); when it changes `threadAgent` ([Advisor mode](../features/work.md#advisor-mode)), also `advisorMode` (on or off) and, when on, `threadAgent`: the agent its threads run on; when it changes the [worktree mode](../features/work.md#worktrees) (also an older app's `threadWorktrees`), also `worktreeMode` (`off`, `sideBySide`, `always`) |
| `bots_reordered` | host | `reorderBots` | — |
| `section_renamed` | host | `renameSection` | `removed`: whether it removed the section (`to` empty or `null`); never the names |
| `computer_renamed` | host | `setComputerName`: the user named a computer of their own | `removed`: whether it went back to the hostname (`name` empty); `outcome` (`renamed`/`failed`), `error` (`other`) when it failed; never the name |
| `bot_deleted` | host | `deleteBot` | — |
| `message_sent` | host | `send` to a chat (a resend counts once; one to a task's thread is `work_messaged`) | `kind`, `agent`, `reply` (whether it quotes a message), `replyPart` (whether it quotes a part the user selected in it), `attachments` (count) |
| `message_steered` | host | *Send now* on a queued message (`steer`), once its outcome is known | `agent`, `how` (`joined` the running turn / `next` turn, the turn ended first / `interrupted` the user's turn / `moved_up` behind other work / `failed`, it waits) |
| `agent_command_sent` | host | The user sends one of the bot's agent's own `/` commands, which goes to the agent as typed ([commands](../features/marketplace.md#commands)) | `agent` (never the command: its name can be the user's own) |
| `side_asked` | host | A `/side <question>` runs off to the side ([commands](../features/marketplace.md#commands)) | `agent` (the harness that answers; never the question) |
| `side_answered` | host | A `/side` question ends | `agent`, `outcome` (`answered`/`unsupported`: the harness can't run without tools/`failed`), `ms` (how long the throwaway agent took) |
| `queued_message_removed` | host | *Remove* on a chat's queued message (`unqueue`; in a task's thread it is `work_steered` `remove`) | — |
| `turn_stopped` | host | `stop` | — |
| `turn_finished` | host | An agent's turn ends: once per agent it ran on, so a turn that fell back once and then answered sends a `failed` and a `done` | `agent`, `outcome` (`done`/`stopped`/`failed`/`needs_setup`/`incomplete`; `needs_setup` is a failure whose `error` is `sign_in` or `not_installed`: the user has a step to take, nothing broke), `stop_reason`, `source` (`user`/`routine`/`group`/`bot`/`host`: the lead opening a call, or the bot telling the user what its tasks reported/`follow_up`: a [follow-up](../features/follow-ups.md) came due/`watchdog`: the bot looking at a task that seems stuck, [watchdog](../features/work.md#watchdog)), `seconds`, `ceiling` (`auto`/`ask`) when a [network rule](../features/codync-network.md#ceilings-auto-and-ask) held the turn to one, `work` (`bot`/`routine`/`request`) only for a turn of a [thread](../features/work.md) on a task (not a group reply thread's, whose `source` is `group`): where the task it works came from (a thread on the bot's own work has `source` `user`, so `work` is what tells it from a turn in the chat); when failed or needs_setup, `error` (`not_installed`/`timeout`/`exited`/`no_model`/`mode_missing`/`sign_in`/`agent_error`/`io`/`other`) and, for `agent_error`, `rpc_code` and `agent_reason` (the adapter's own category, else one the host reads from the message, which is never sent: `session_ended`/`rate_limit`/`quota`/`overloaded`/`context`/`model`/`proxy`: the agent sent a connection to a proxy it can't use, such as a SOCKS proxy without `python-socks`/`network`/`provider`/`unknown`) |
| `agent_fell_back` | host | A turn moves on to the bot's next agent ([agent fallbacks](../features/agent-fallback.md)) | `agent` (the one that couldn't answer), `reason` (`usageLimit`/`outOfCredits`/`rateLimited`/`overloaded`/`signedOut`/`notStarting`/`modelMissing`/`modeMissing`), `loginProfile: true` when the step it left or the one taking over runs on a [login profile](../features/login-profiles.md) (never which) |
| `agent_switched_by_user` | host | The user moves a bot with a conversation to another agent or login profile; its next message carries a recap ([agent fallbacks](../features/agent-fallback.md)) | `agent` (the one switched to), `loginProfile: true` when it runs on a login profile (never which) |
| `handoff_carried` | host | An agent taking over a bot's chat is told what came before ([the handover ledger](../features/agent-fallback.md#the-handover-ledger)) | `agent` (the one taking over), `loginProfile: true` when it runs on a login profile (never which), `kind` (`recap`: a new session / `move`: a new session after the user moved the bot to another folder / `catch_up`: a session it had), `bytes` (the size of what it was told, never the text), `window_known` (whether a recap was sized to the agent's window; always `false` for a catch-up) |
| `agent_retired` | host | A bot's agent stops between turns to give back its processes (`agent/bot/lifecycle.rs`); the next message starts it again | `agent`, `reason` (`idle`: every session unused for 30 minutes; `routine_finished`: a routine run ended with no other session open; `session_not_closed`: a routine run ended and the agent couldn't close its session; `servers_lost`: before a turn, the agent had dropped Codync's MCP servers from its open session, so it starts again and reopens it (OpenCode 2.x, `agent/bot/session.rs`)) |
| `own_folder_versioned` | host | A bot's own folder got its first version in the git repository that keeps a version before and after each turn ([versions](../features/bot-workspaces.md#versions)) | — |
| `own_folder_save_failed` | host | Saving a version of a bot's own folder failed (the turn goes on) | `stage` (`init`/`busy`: git was at work in the folder, so no version this time/`look`: listing the files too big to keep/`add`/`unreadable`: saved without files git couldn't read/`commit`), `reason` (`permission`/`long_path`/`unreadable_name`/`locked`/`nested_repository`/`other`; never git's own words, which name files) |
| `context_compacted` | host | Codync starts summarizing a bot's chat ([context and memory](../features/context-and-memory.md)) | `agent`, `when` (`turn_end`/`idle`), `threshold` (the bot's Summarize long chats: `early`/`nearLimit`/`tokens`) |
| `usage_read_failed` | host | Reading an agent's usage stopped, once per failing run, for the readers that start the agent's server or read a CLI's JSON report ([usage limits](../features/usage-limits.md#failures)) | `agent`, `stage` (`start`/`session`/`no_command`/`prompt`/`timeout`/`parse`: the agent's report changed format) |
| `model_list_fetched` | host | The host read an agent's model list from the agent (`agent::auth::model_cache`) | `agent`, `outcome` (`loaded`/`failed`), `background` (true when a kept list answered the client, or at start), `seconds` |
| `session_reset` | host | `newSession` | — |
| `permission_answered` | host | `respondPermission` | `choice` (`allow_once`/`allow_always`/`reject_once`/`reject_always`/`other`) |
| `reaction_added` | host | `react` | — |
| `handoff_answered` | host | `editHandoff`, `keepConversation` | `action` (`edit`/`keep`) |
| `routine_saved` | host | `saveRoutine` | `folder` (it names a folder of its own) |
| `routine_toggled` | host | `setRoutineEnabled` | `enabled` |
| `routine_deleted` | host | `deleteRoutine` | — |
| `routine_run` | host | `runRoutine` | — |
| `routine_retried` | host | `retryRoutineRun` (the retry button on a failed run's notice) | — |
| `chain_limit_reached` | host | A bot chain stopped at its handoff limit and left the user its Continue notice, once a turn ([bot collaboration](../features/bot-collaboration.md#limits)) | `via` (`message`: `message_bot`, here or to another computer, `work`: `add_task`) |
| `chain_continued` | host | `continueChain` (Continue on that notice) | — |
| `routine_progress_saved` | host | A bot's `save_progress` finished ([progress note](../features/routines.md#progress-note)) | `outcome` (`saved`, `too_long`, `not_found`, why its text was refused: `hidden`, `prompt_link`, `instruction`, `secret`, `other`, or `failed`: the host couldn't save it), `tokens` (the note's estimated size, never its text) |
| `follow_up_set` | host | A bot's `follow_up` finished ([follow-ups](../features/follow-ups.md)) | `outcome` (`set`, `invalid`: no wait or note, `elsewhere`: asked from another bot's request, why the note's text was refused: `hidden`, `prompt_link`, `instruction`, `secret`, `other`, `limit`: ten waiting, `chain`: too many in a row, or `failed`: the host couldn't save it), `minutes`, `chain` (follow-ups in a row before this one), `tasksUnderWay` (set while tasks it added are waiting or working, from a turn of its own chat: the answer tells it their reports come by themselves) |
| `follow_up_fired` | host | A follow-up's turn begins | `late` (`true` when over a minute past due: the computer was off or asleep) |
| `follow_up_cancelled` | host | A waiting follow-up was dropped | `by` (`bot`: `cancel_follow_up`, `user`: ✕ in the routines list, the API call `cancelFollowUp`, so with `client` and a phone's `platform`; not sent when the follow-up was already gone, `stop`: the bot's Stop) |
| `work_added` | host | A bot's `add_task` finished, the user started a thread (`bot`: false for one without a bot), or a routine's run or another bot's request went into a box ([work](../features/work.md)) | `outcome` (`added`, `elsewhere`: not the bot's own chat, `invalid`: no title or brief, `after` names no live task, or `folder` isn't a full path of a folder that exists, `full`: 20 tasks wait already, `hops`: too many in a row, `failed`), `after` (it follows another task), `source` (`bot`: `add_task`, `routine`, `request`; the last two are always `added`), `folder` (where its thread works, never the path: `home`, the bot's own folder, `project`, one of its projects, `other`; for a thread without a bot `own`, its own folder, or `other`; on an added task of the bot's or a thread the user started), `place` (where the task asked to work, as it applies: `here`, `worktree`; absent when the bot's worktree mode decides, and when a worktree was asked of the bot's own folder or outside a git repository), `workflow` (a thread the user started beside a workflow to build it), `login` (a thread the user started on a login picked for it), `files` (a thread the user started with files), `mcp` (an outside app started the thread over MCP, [MCP access](../features/mcp-access.md)) |
| `mcp_client_created` | host | The user gave an outside app MCP access (a token) on the computer | `access` (`readOnly`, `ask`, `auto`, `full`), `scopes`, `plainThreads` (it may start threads without a bot), `allBots` (it may use every bot) |
| `mcp_client_revoked` | host | The user revoked an app's MCP access | — |
| `mcp_call` | host | An outside app, a session on this computer or the cloud assistant called a worker tool ([MCP access](../features/mcp-access.md)) | `tool`, `class` (`reads`, `startsThreads`, `writesThreads`, `writesOwnerWork`), `outcome` (`ok`, `refused`, `failed`), `code` (the refusal's: `capability_denied`, `mode_escalation_denied`, `not_found`, `invalid_request`, `rate_limited`, `revoked`, `expired`), `cloud` (through the connector); never arguments, names or text |
| `mcp_thread_launched` | host | An outside app started a thread over MCP | `agent` (backend id), `approval` (`ask`, `auto`, `full`), `plain` (without a bot), `folder` (it named a folder; never the path), `cloud`, `replayed` (a retry with the same `clientRequestId`) |
| `work_finished` | host | A task of a bot's box ended | `outcome` (`done`, `failed`, `stopped`), `agent` (the agent its thread was given; none for a task stopped while it waited; a turn that fell back names the agent it ran on in `turn_finished`), `error` (only when something went wrong: `start`: its thread's turn never began, whose reason is its `turn_finished` (`work` set, `stop_reason` `start_failed`), `dispatch`: the host couldn't give it to its thread, so no agent was asked, `agent`: its agent failed mid-turn, `ended_early`: the turn ended short of `end_turn`, `restart`: a host restart cut it off twice, `lost`: the hourly look found its thread running nothing, twice, `no_report`: `done` with nothing to report, `timed_out`: a routine's run passed its time limit, `background`: its thread ended its turn again while what it started in the background still ran, after it was asked to wait; a run or a request ends on the first `restart` or `lost`), `minutes`, `waitedMs` (from added to started; absent for a task that never started), `source` (`bot`, `user`, `routine`, `request`), `worktree` (its thread worked in a git worktree of its own), `kept` (only when that worktree was left in place: it had changes or commits; absent for one removed, and for a stopped task, whose worktree is looked over later), `worktreeGone` (only when that worktree's folder was already gone when it was looked over: its thread or the user removed it), `worktreeFailed` (only when it was to have a worktree and git couldn't make one, so it worked in the bot's folder), `held` (only when its thread was asked once to wait for what it left running, `work_held`: `done` means it then reported, `error: background` that it ended early again) |
| `thread_tool_refused` | host | A thread called a tool only the chat may call: one of the `chat` server's its list leaves out (`work::chat_only`), or a `routines` or `team` tool on the bot's own work ([work](../features/work.md#how-a-threads-session-begins)) | `tool` (the tool's name) |
| `work_steered` | host | A task was changed, or a message that waited in its thread was sent now or removed | `how` (`first`, `now`: cut in, `replace`, `stop`, and from the user only `drop`, `retry`, `sendNow`: `steer` with a `taskId`, `remove`: `unqueue` with a `taskId`), `by` (`bot`: `steer_task`, `user`: the API calls `workFirst`, `workCutIn`, `stopWork`, `dropWork`, `retryWork`, `steer`, `unqueue`, so with `client` and a phone's `platform`) |
| `work_over_ceiling` | host | A bot's own work took more seats than its `maxThreads` ([the dispatcher](../features/work.md#the-dispatcher)) | `cause` (`reopened`: the user wrote to a thread that had ended, which works again at once; `dispatch`: a dispatcher pass seated more work past it than it found, the bug fixed in 2.55.0; never a thread the user started, which takes no seat), `over` (how many past it) |
| `work_told` | host | A bot's `tell_task` finished: it passed words on to one of its tasks, or was refused ([talking to a thread](../features/work.md#talking-to-a-thread)) | `outcome` (`told`, `failed`), when told `to` (`waiting`: kept for when it starts, `working`: a message in its thread), when failed `error` (`invalid`: no task or text, or text too long, `ended`, `read_only`: a routine's run or another bot's request, `not_started`, `gone`, `users`: a thread the user started, `other`: an unknown task or a failure), `now` (asked to hand it over at once, cutting its turn short where the agent can't take it in mid-turn); never the text |
| `work_recalled` | host | A bot's `recall_task` finished ([its tools](../features/work.md#tools-on-the-chat-mcp-server)) | `by` (`task`: one task by id, `query`, `latest`), `outcome` (`found`, `none`: no task matched, `failed`: an unknown task or a failure); never the query or what it found |
| `threads_deleted` | host | Threads that last ended longer ago than the computer's Delete old threads (`threadKeepDays`) keeps them were deleted, with their transcripts and own folders ([older threads](../features/work.md#older-threads)); sent only when some went | `count`, `days` (the choice) |
| `older_threads_listed` | host | An app listed a page of older threads (`olderThreads`, [older threads](../features/work.md#older-threads)) | `count` (rows on the page), `more` (the host has older ones), `first` (the first page, not one further back) |
| `task_asked` | host | A bot's `ask_task` finished ([tools](../features/work.md#tools-on-the-chat-mcp-server)) | `outcome` (`answered`: the thread answered within the minute, `late`: it didn't, so any answer comes as a turn of its own, or the task ended first, `refused`: no task or question, a task that waits or ended, a thread the user started, a routine's run or another bot's request, or one question already waiting for that task); never the question or the answer |
| `chat_asked` | host | A thread's `ask_chat` finished ([tools](../features/work.md#tools-on-the-chat-mcp-server)) | `outcome` (`answered`: its bot answered within 270 seconds, `unanswered`: it didn't or the task ended first, `refused`: no question, not a task the bot handed out, or one question already waiting); never the question or the answer |
| `worktree_fill_failed` | host | A file `.worktreeinclude` lists couldn't be copied into a new worktree, or a shared folder couldn't be linked there; the thread starts anyway ([filling a new worktree](../features/work.md#filling-a-new-worktree)) | `stage` (`include`, `link`); one event a file or folder, never its path |
| `worktrees_tidied` | host | At host start, worktrees no task knew any more went because their commits were merged ([worktrees](../features/work.md#worktrees)); sent only when some went | `removed` (how many) |
| `bot_project_added` | host | Projects were added to a bot, by any app or a managing bot ([where a thread works](../features/work.md#where-a-thread-works)) | `count` (how many); never a path |
| `bot_project_removed` | host | Projects were taken off a bot | `count` (how many); never a path |
| `bot_projects_migrated` | host | At host start, once: bots that worked in a project moved to their own folder, the project kept as their first ([where a thread works](../features/work.md#where-a-thread-works)); sent only when some moved | `count` (how many bots) |
| `work_held` | host | A thread ended its turn while work it started in the background still ran (a detached command, when its agent doesn't report its background work), so its task stays working and the thread is asked once to wait for it ([work](../features/work.md#background-work-left-running), #634) | `agent` (its thread's backend), `source` (`bot`, `user`, `routine`, `request`) |
| `thread_background` | host | A thread's agent reported a piece of work it runs in the background, or its end ([work](../features/work.md#background-work-its-agent-reports)) | `agent` (the thread's backend), `kind` (`shell`, `workflow`, `monitor`, `other`), `outcome` (`started`, `completed`, `failed`, `stopped`) |
| `thread_agent_turn` | host | A thread's agent began a turn by itself, to answer what its background work said as it ended, with no turn of the thread's running ([work](../features/work.md#background-work-its-agent-reports)) | `agent` (the thread's backend) |
| `work_needs_sign_in` | host | A task's turn couldn't go on until the user signs in to its agent, so the task waits for them (its card in the bot's chat) instead of failing ([work](../features/work.md#fallbacks-and-sign-in)) | `agent` (the backend whose sign-in it waits on), `source` (`bot`, `routine`, `request`) |
| `work_messaged` | host | The user wrote to a task's thread (`send` with a `taskId`, [talking to a thread](../features/work.md#talking-to-a-thread)); a resend counts once | `outcome` (`sent`, `failed`), `attachments` (how many files, never their names), when sent `reopened` (the task had ended and works again) and `queued` (a turn ran, so the message waits), when failed `error` (`read_only`: a routine's run or another bot's request, `not_started`, `gone`: its thread is no longer kept, `unsupported`: a quote or a call, `other`), `client`, a phone's `platform`; never the text |
| `watchdog_flagged` | host | The watchdog found one of a bot's own working tasks looking stuck, or a card of its thread unanswered for 2 hours ([watchdog](../features/work.md#watchdog)) | `signal` (`looping`: the same tool call 6 times in a row, `failing`: 5 failed tool calls in a row, `quiet`: no new step for an hour, `card`), `action` (`woke`: a turn in the bot's chat, `reminded`: a needs-you push for the card, `skipped`), when skipped `reason` (`cooldown`: the bot was woken for that thread in the last hour, `rests`: the chat's own agent rests, `near_limit`: it is near its usage limit); a skip is sent once per thread and reason in a row; never a title or text |
| `dev_server_started` | host | A bot's `start_dev_server` finished | `outcome` (`port`, `no_port`, `exited`, `refused`, `limit`, `failed`) |
| `dev_server_stopped` | host | A dev server ended | `by` (`user`, `bot`, `restart`, `exited`, `failed`) |
| `dev_server_action` | host (`devServerStop`, `devServerRestart`, `devServerRemove`, `devServerLogs`), host `track` (desktop, terminal UI), iOS, Android | Someone acted on a dev server | `action` (`stop`, `restart`, `remove`, `logs`, `open`, `copy`) |
| `dev_server_detected` | host | A bot left a listening program running through its own shell | `kind` (`shell`) |
| `voice_call_started` | host `track` (desktop), iOS, Android | A voice call starts, with the engine it really uses after any fallback | `engine` (`on_device`; `openai`/`gemini` realtime; `cloud`: cloud speech to text and back) |
| `voice_call_quality` | host `track` (desktop), iOS, Android | One engine of a call is replaced or the call ends | `engine` (as `voice_call_started`), `ready_ms` (milliseconds until the provider confirmed the session and the microphone delivered; left out if it never was), `reconnects`, `stuck` (`none`/`connecting`/`reconnecting` over 20 s/`speaking`: playback stalled after the voice's turn), `failure` (`none`/`microphone`/`connection`/`provider`); with Gemini's Google Search on for that engine (the computer confirmed it), `google_search` (`true`) and `searches` (answers that came with Google's search suggestions; never the query, answer or links), left out otherwise |
| `voice_call_finished` | host | `endCall` (older apps `logCall`) | `seconds` |
| `remote_screen_opened` | host | `screenPrepare` (each connection, reconnects included; the bot details' Computer tab picture counts too, once per click on Click/Tap to see the screen or on continuing after a pause; opening the tab alone sends nothing) | — |
| `remote_screen_paused` | host `track` (desktop), iOS, Android | A computer's screen stops streaming after 5 minutes with nobody touching the app | `screen` (`bot_computer`: the bot details' picture, `remote_screen`: the full viewer) |
| `remote_screen_finished` | host | A viewer's screen session ends (closed, expired, revoked, Remote screen turned off, the helper restarting; any client; the Computer tab picture's sessions included) | `platform` (the viewer's), `outcome` (`connected`/`not_connected`: the helper answered but the picture never arrived/`failed`: the helper couldn't answer/`abandoned`: reserved, never offered), `relay` (TURN servers handed out), `seconds` (from `screenPrepare`) |
| `screen_taken_over` | host | `screenTakeover` (taking control, not handing it back) | — |
| `connector_installed` | host | `installConnector`; a Composio app once its connection is `active` | `connector` (catalog name, `composio` or `custom`) |
| `connectors_imported` | host | `importConnectors` | `count` |
| `connector_removed` | host | `removeConnector` | — |
| `connector_updated` | host | `updateConnector`, whether or not the edit was saved; a remote edit can remain saved when verification reports `failed` / `wont_start` | `outcome` (`ready`: verification passed, including a retry of unchanged remote settings; `saved`: name or description only; `failed`); on failure `error` (`invalid`, `refused`, `wont_start`, `conflict`, `other`). Never the connector, its fields, values or the error's message |
| `connector_signin_started` | host | `connectorSignIn` | — |
| `skill_installed` | host | `installSkill` | `custom` |
| `skill_removed` | host | `removeSkill` | — |
| `skill_written` | host | A bot's `save_skill` (`chatCall`) | `change` (`new`/`update`) |
| `team_managed` | host | A manager bot's `create_bot` or `update_bot` (`manageCall`) | `tool` (`create`/`update`), `fields`: the settings it passed by tool argument name (`name`, `model`, `modelOptions`, `routines`, …); when it failed `outcome` `failed` and `error` (`options`: a model setting the agent doesn't list; `catalog`: the agent's model list didn't load; `denied`: the approval card wasn't allowed in time; `stale`: the team lock refused it, what its card showed had changed since; `other`); never their values or the bot |
| `computer_lock_waited` | host | A bot's or thread's `computer` call found another session's turn holding the computer and waited (the computer lock, up to 2 minutes) | `outcome` (`taken`: the other turn ended and it took the computer; `busy`: still held when the wait ran out, so the call was refused naming the holder; `refused`: the user took over meanwhile), `thread` (the waiting session is a thread) |
| `artifact_published` | host | A bot's `publish_artifact` (`chatCall`) | `change` (`new`/`update`), `card` (whether a new card went into the bot's chat), `quiet` (an update with `notify: false` that refreshed the artifact's existing card instead; never both true), never its title |
| `voice_note_sent` | host | A bot's `send_file` with text (`chatCall`): a message that carries a voice note | never the file, its name or the text |
| `bot_quoted` | host | A bot's `send_message` or `send_file` with `reply_to` (`chatCall`): `tool` (`message` \| `file`), `outcome` (`quoted`, or `unquoted` when the id couldn't be quoted). A voice note with a quote counts as `voice_note_sent` | never the id, the text or the quote |
| `voice_note_played` | host `track` (desktop), iOS, Android | A voice note's play button starts it from its beginning (not a resume) | `outcome` (`played`/`failed`), `error` when failed (`load`: fetching or opening it; `playback`: starting it), never which note |
| `share_sent` | iOS, Android | Send in the [share sheet](../features/share-to-bot.md). iPhone: once the computer took it or Send failed, and once as `failed`/`read` when the sheet opens with a file it couldn't read (the share extension leaves it for the app, which sends it on its next trip to the foreground); Android: once handed to the chat or Send failed | `outcome` (`sent`/`queued`: the computer was offline; `failed`), `error` when failed (`offline`: files while the computer is offline; `unreachable`; `unauthorized`: this phone isn't let in or needs an update; `read`: a file couldn't be copied in; `upload`; `send`), `files` (count), `text` (whether it had a message), `recent` (the bot came from Recent), never names or content |
| `composer_files_pasted` | iOS, Android | Paste attaches files to a message box: its field's own Paste (edit menu, ⌘V) or Paste in its + menu, once per paste | `from` (`field`/`menu`), `files` (count attached), `outcome` (`attached`; `failed`: none was added, with `error` `unreadable` when none could be read, or on iOS `too_large` when every file was over 100 MB; Android reports a file it couldn't copy in, size included, as `unreadable`), never names or content |
| `credential_saved` | host | A key, login or vault is saved (clearing one isn't) | `kind` (`login`/`onepassword`/`connector`/`composio`/`voice`/`agent_env`) |
| `credentials_reset` | host | Every saved credential is deleted (`resetCredentials`) | `outcome` (`done`/`failed`), `error` (`other`) when it failed |
| `bot_terminal_opened` | host | `botTerminal` (a bot's Terminal tab, in its folder) | — |
| `agent_setup_started` | host | `agentSetup` (an agent's install or sign-in terminal) | `agent`, `loginProfile` (`true` for one of its [login profiles](../features/login-profiles.md)) |
| `agent_setup_finished` | host | An install or Codync's Node.js ended on the computer, with or without an app watching ([background installs](../features/marketplace.md#background-installs)) | `step` (`install`, `node`), `outcome` (`done`, `failed`, `stopped`: the user stopped it), `agent` |
| `agent_signed_in` | host | `agentAuthenticate`, or a check that finds a login profile signed in | `agent`, `loginProfile` (`true` for a login profile) |
| `login_profile_changed` | host | A [login profile](../features/login-profiles.md) is added, renamed or removed, or an API key one gets keys; never its name, a variable's name or a value | `action` (`add`/`rename`/`remove`/`keys`), `agent` on `add` and `rename`, `kind` (`account`/`apiKey`) on `add`, `typed` and `imported` (how many variables) on `keys`; when it couldn't: `outcome` (`failed`) and `error` (`in_use`: a bot, a running agent or an open sign-in still uses it; `unsupported`: the agent keeps one sign-in, so it can't have an account profile; `bad_name`: a variable name that isn't the user's to set; `not_in_shell`: the login shell doesn't set an imported name; `too_many`: more variables than a profile holds; `other`) |
| `reach_account_answered` | host `track` (desktop) | The ask before *Reach from anywhere* turns on for a computer in no account ended | `outcome` (`added`/`own_relay`/`cancelled`/`failed`), `error` on `failed` (`unreachable`: the cloud couldn't be reached; `refused`: it refused; `host`: the host failed) |
| `setting_changed` | host, iOS, Android | A setting is switched | `setting` (host: `remote_access`/`remote_access_url` (`on`: a relay address is saved, never the address)/`approval` (`on`: approved without the code)/`automatic_updates`/`remote_screen`/`cloud_assistants`/`auto_order` (a bot with a new message moves to the top)/`thread_keep_days` (Delete old threads; `on`: deleted after some days, with `days`, 0 for keep forever)/`voice_server` (`on`: the OpenAI voice engine uses a server of the user's own, never its address; when it wasn't saved: `outcome` (`failed`) and `error` (`bad_address`: not https, or http off this computer; `unreachable`: the server didn't answer; `refused`: it didn't take the saved key; `unsupported`: Gemini, or a cloud computer; `other`))/`usage_shown` (with `agent`: which agent's limits the Usage screen lists)/`usage_order` (the agents were arranged); phones: `push`/`live_activities`; iOS: `icon_badge` (the unread count on the app icon)), `on` |
| `host_update_installed` | host | `installHostUpdate` | — |
| `network_joined` | host | `networkCreate` / `networkJoin`: the computer is in a network of the user's computers | `via` (`create`/`invite`), never a name, invite or connector address |
| `network_changed` | host | `networkInvite` / `networkPromote` / `networkRemove` / `networkRecover` / `setNetworkRules` / `networkLeave` | `action` (`invite`/`promote`/`remove`/`recover`/`rules`/`leave`); for `rules`, how many rules there now are at each level (`allow`, `auto`, `ask`, `deny`); never a computer's name, the invite, the recovery code or whom a rule names |
| `network_failed` | host | A network step failed: a saved network didn't start with the host, a bot's letter to another computer didn't go (refused, or no such computer; one queued for a computer that's away isn't a failure), a request's outcome didn't go back, a letter from another computer couldn't be taken in, a turn under a rule's ceiling (`auto`, `ask`) didn't start because the bot's agent has no mode careful enough, a network saved before the `auto` default couldn't keep the computers already in it at `allow`, or a `network*` call failed | `stage` (`start`/`send`/`reply`/`receive`/`ceiling`/`migrate`/`action`); for `action`, the call's own `via` or `action` as on `network_joined` / `network_changed`; never the error's text, a name or an address |
| `approvals_sync_failed` | host | A bot's Approvals (permission and mode) didn't reach one of its sessions: at host start a thread wasn't approved as its bot is (a change the last process didn't pass on; fixed then), a change couldn't be saved to the bot's threads, or a running turn's agent didn't switch to the new mode (it is switched again before its next turn) | `stage` (`stale`/`save`/`switch`); never a name or the error's text |
| `network_session` | host | A coding agent's session used its Network mailbox (`codync-host mcp network`): it first called and got an address, took another one (`set_name`), a letter was left for it, `check_inbox` handed it letters, one of this computer's bots left it a request (`asked`, or `ask_failed` when its notice or letter couldn't be saved), it answered such a request, such a request ended unanswered (waited a week, or dropped unread from a full inbox), its agent ran our hook for the first time (`hooked`), a hook told it letters wait (`told`), its MCP server started telling it of letters itself (`pushes`) and told it (`pushed`), a letter didn't wake it because it was woken too often that hour (`wake_limited`), or its MCP server couldn't write the notice to its inbox socket (`push_failed`) | `action` (`registered`/`renamed`/`posted`/`read`/`answered`/`asked`/`ask_failed`/`expired`/`dropped`/`hooked`/`told`/`pushes`/`pushed`/`wake_limited`/`push_failed`), `kind` (the agent: `claude-code`, `codex`, …); never an address, title or letter |
| `network_setup` | host `track` (`cli`) | `codync-host network setup` set up or removed one coding agent's Network mailbox (MCP server, hooks), counted when the host runs | `agent` (`claude-code`, `codex`, …), `outcome` (`added`, `current`: nothing to change, `foreign`: a `codync` server that isn't this host's was left alone, `removed`, `failed`: the agent's CLI or file refused), `error` when it failed (`unreadable_config`: a config file it can't read or edit, like one with comments; `cli_refused`; `cli_missing`: the CLI didn't start; `write`) |
| `decision_asked` | host | The actor saved and published a choice card | `options`: how many it offered (0: the user's own words answer it); `asker`: `tool` (`request_decision`) or `agent` (the agent's own question, `elicitation/create`); never the question or its options |
| `decision_answered` | host | The actor delivered a choice to its live waiter, or the open card took one after its call ran out, once | `via`: `button`, `text` (a typed option or its number), `custom` (the user's own words) or `late` (the open card, by a press or the next message); never which option or the words |
| `decision_expired` | host | A choice card stopped waiting unanswered, once per card | `reason`: `timeout` (a thread's card only), `asked_again` (a new card replaced the open one), `cancelled` (the agent cancelled its call), `stopped`, `turn_ended`, `other_message` (the user sent files, a quote, a `/` command or call speech instead) or `restart`; never the question or its options |
| `decision_failed` | host | The user's choice was saved but its call had already stopped waiting, so the bot never got it | none |
| `elicitation_replied` | host | The agent's own question (`elicitation/create`) got its reply, once per question | `action`: `accept` (the user answered on its card), `cancel` (its card stopped waiting unanswered; `decision_expired` says why) or `decline` (no card asked it); for `decline`, `reason`: `mode` (not a form), `session` (not the running turn's session), `no_turn`, `elsewhere` (a room's turn, a routine's run, another bot's request, a host-started or stopped turn, or a thread's free-text question), `busy` (another card waits), `message` (no question, or one over 2000 characters), `fields` (none or several), `number`, `multi_select`, `other_type`, `text_rules` (a pattern, format or length limit) or `options` (fewer than 2 or more than 12, repeated or too long); never the question, its options or the answer |

## Screens

`screen_viewed` names one screen per value, the same on every client that has it:

| `screen` | iOS / Android | Desktop | Terminal UI |
|---|---|---|---|
| `bots` | Bots tab | — (always shown) | — |
| `workflows` | Workflows tab | Workflows page | — |
| `workflow` | a workflow's details | — | — |
| `workflowEditor` | — | a workflow's graph | — |
| `workflowRun` | a workflow run | a past run or version of the graph | — |
| `workflowStep` | a step run on its own, opened from its notification | — | — |
| `state` | State, opened from Settings | — | — |
| `chat` | a conversation opened | a conversation opened | a conversation opened |
| `trace` | full conversation | full conversation | full trace |
| `bot_details` | bot details | details panel | settings page |
| `bot_computer` | the Computer tab in bot details | the details panel's Computer tab | Computer page |
| `bot_browser` | — | the details panel's Browser tab | — |
| `side_chat` | — | the bot's chat as a tab of the panel beside one of its threads | — |
| `memory` | bot memory (Android: the Memory tab in bot details) | memory tab | memory overlay |
| `routines` | routines (iPhone: a routine's editor, the list being part of bot details) | a routine's editor | the bot's Details page (its work, follow-ups and routines) |
| `marketplace` | extensions | extensions | marketplace overlay |
| `settings` | Settings tab | settings | — |
| `computers` | Computer management, from Manage computers or a link | computers & devices | — |
| `usage` | usage | usage | usage overlay |
| `account` | account sheet | account panel | — |
| `pairing` | pair a computer after setup (first run: `onboarding_step_viewed`) | pair a phone | pair overlay |
| `voice_settings` | voice chat settings | voice chat settings | — |
| `remote_screen` | remote screen | another computer's screen (sheet) | — |
| `computer_access` | — | computer access | — |
| `help` | — | — | keys overlay |
| `library` | a chat's Library (iPhone: the details tab; Android: its sheet) | library tab | library overlay |
| `artifact` | an artifact's viewer | an artifact's viewer | — (opens in the browser) |
| `network` | network sheet (Network on a computer's card in Manage computers) | — (part of `computers`) | network sheet |
| `thread` | a task's thread: its thread's transcript and the composer, pushed inside the bot's details sheet from the task's row | a task's thread, in the inspector's panel in place of Details | a thread's transcript page with its composer, opened from a task's row |
| `all_work` | the Threads tab: every bot's work | the Threads page of the window's rail | the Work page (`E` from the roster) |

## Funnels

The *Onboarding & conversion* dashboard in PostHog reads these steps, each per `$os`:

- **Desktop**: first `app_opened` (or `host_setup_failed`) → `sign_in_started` → `signed_in` →
  `onboarding_completed` → `computer_access_finished` → `pairing_code_created` → `device_paired` →
  `message_sent` with `client = remote` (Activated).
- **iPhone / Android**: first `onboarding_step_viewed` `welcome` → `sign_in_started` → `signed_in`
  → `install` → `scan` → `computer_paired` → `message_sent` with `client = remote` on that
  `computer`; an account with computers goes `choose` → `access_requested` → `computer_paired` (`via = account`), or `choose` → `install`. Starting a cloud computer from `install` or `choose` goes `cloud_computer_created` → `cloud` → `onboarding_completed` (`via = cloud`). The sign-in steps are the welcome screen's sign-in rate (required 2.35.0 to 2.40.x); `continued_without_account` takes the other way from 2.41.0.
- **Star**: `star_prompt_answered` with `starred` ÷ all `star_prompt_answered`, per `ask`.
- **Website**: `$pageview` → `download_clicked` (per `platform`) → the first `app_opened` that day
  (counts only, no link between a visitor and an install).

## Website

codync.dev counts visits without cookies or anything stored on the visitor's device
(posthog-js `cookieless_mode: 'always'`, which needs the project's *cookieless server hash mode*;
without it PostHog drops these events): `$pageview`, `$pageleave` (time on page and scroll depth), `$web_vitals` (load speed, without attribution), `download_clicked` (`platform`:
`mac`/`windows`/`linux`/`ios`/`android` (the store links); `linux` counts the Linux download links (x86_64 and arm64) and copies of the install command; the Homebrew `mac` is a copy of its command),
`link_opened` (`link`: `issues`, `github`, `discord`, `telegram` (the backup for anyone who can't reach Discord), `feishu` (the China community group), `product_hunt`, `ko_fi`, `demo` and `cloud_new`, the homepage's "New" link to the Codync Cloud card). One document-level click listener in `web/app/analytics.tsx` matches each
link's `href` against its `links` table, so a new link needs a row there to be counted; the film counts as `demo` when focus moves
into its frame. Events go through the site's own `/e` path, which `web/vercel.json` rewrites to
PostHog, so content blockers don't drop them; only Vercel has the rewrite, so `next dev` on a LAN
address sends nothing that arrives.

## Store review invitations (iPhone App Store, Android Google Play)

These events use the existing phone sender, identity, environment, version and analytics
opt-out. No conversation content, message nonce, bot ID or review text is included.

| Event | When | Properties |
| --- | --- | --- |
| `review_requested` | The persisted cooldown is consumed and StoreKit (Android: Google Play's in-app review) is about to be called | `prompts` (count), `policy: v2` |
| `review_request_failed` | Android only: Google Play's in-app review API failed after `review_requested` (StoreKit reports nothing) | `error`: `no_play_store`, `invalid_request`, `internal`, `other` |
| `review_link_opened` | The person taps Rate on the App Store (Android: Rate on Google Play) in Settings | `source: settings` |

`review_requested` does not mean the system displayed a prompt or the person submitted a
rating. Neither StoreKit nor Google Play provides those outcomes. The [invitation policy](../features/review-invitation.md)
describes timing, exclusions, and cooldowns.

Both phones also report `link_opened` with `link: issues` for their independent **Report an issue** action, and `link: app_store` for **Update Codync** (Android opens Google Play).
