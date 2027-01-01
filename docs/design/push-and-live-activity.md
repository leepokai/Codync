# Notifications, Live Activities and Dynamic Island

Updated: 2026-12-12. This describes the implemented notification contract and its delivery limits. Deployment and real-device acceptance are separate from local tests.

## Experience

| Event | Notification | Live Activity / Dynamic Island |
| --- | --- | --- |
| A task is sent from this iPhone | No alert | Start one activity for this bot as the message leaves: Sending (orb), then Working once the computer accepts it |
| The computer is offline (message waits in the relay mailbox) | No alert | Waiting for your computer (computer symbol), never marked delayed; Working when the computer picks it up |
| The message couldn't be sent | No alert (the chat shows Failed to send) | Failed, “Couldn't send”, then dismiss after 60 seconds; a message taken back out of the mailbox ends the activity |
| Working | No alert for each tool call | Bot identity and working orb |
| Work away from the chat ([tasks](../features/work.md#outside-the-chat)) while the chat is idle | A thread a bot started (its `add_task`, a routine's run) never alerts: its report is the bot's message, which alerts as a reply does, and its card alerts from the bot's chat. A thread the user started alerts as a chat does (its replies, its failure, its cards), and the alert opens the thread (`threadId`), with or without a bot ([notification dots](notification-dots.md#push)) | Working while the box holds a task that is working or waiting, or a report the chat hasn't taken; Needs you while a task waits on its card (until it is answered: a press, or for a choice card the user's message in that thread). The activity doesn't end with the chat's turn, and ends (Done) once the box is empty and the chat idle |
| Input or permission needed | Bot name (followed by “needs you” for an approval card or a sign-in), “Response needed”, request summary; “Review request” action. A task's card that waits 2 hours alerts once more ([watchdog](../features/work.md#watchdog)); [a silent agent's](../features/chat-messages/silent-turns.md) alerts nobody | Needs you; keep the activity alive |
| Completed (sent once the last queued message is answered) | Bot name, “Task complete”, final reply preview; “Open conversation” action | Done, then dismiss after 60 seconds |
| Failed (an error, or the turn stopped short: output/step limit, refusal) | Bot name, “Task failed”, failure summary; “Open conversation” action | Error state, then dismiss after 60 seconds |
| No fresh update for 15 minutes | No synthetic failure alert | Update delayed; never infer completion |

The encrypted title is limited to 80 characters and the body to 400 characters. The body is an excerpt of the agent's final answer, not a newly generated summary. System notification previews, text truncation, Focus, sounds and delivery timing remain controlled by iOS. There is no invented completion percentage or per-tool notification stream.

Notification actions open the scoped conversation. Permission approval still requires the normal in-app permission card. An account mismatch does not navigate into another account. Only the selected account's notifications should show, on iOS as on Android: [accounts on a phone](../architecture/connections.md#accounts-on-a-phone). Notifications are grouped by computer plus bot. Muted and hidden bots do not alert (the hidden box of threads without a bot does: those threads are the user's own). The existing host-wide suppression while an iOS event connection is open remains in place; independent foreground suppression for multiple phones is not implemented.

Each computer's card in Computer management has a Push notifications row with that computer's [level](#levels) (a switch for a host without levels): Off saves it with that computer on this phone and calls `unregisterDevice` on that computer only, so it drops its alert ticket while the others keep theirs (Live Activities are unaffected; Android saves the level with each computer the same way). Settings → Notifications requests access or opens the system notification settings. Per-bot notification preferences remain in the bot editor. State → Live Activity controls automatic activity creation and shows system authorization. Turning it off ends this phone's activities. State → Dynamic Island shows the same switch: iOS renders one activity in both places and offers no island-only opt-out. Under the bot's row (above Review when the bot needs you), the Lock Screen card shows a progress line, four segments in the state's color that fill as the task moves (one while sending or queued, two while working, three when the bot needs you, four once it ends), the same line as Android's Live update. The expanded island centers the bot name and current step under the camera, between the avatar and the orb (both vertically centered), so no text reaches the island's 44 pt corners. Its bottom row shows the elapsed time (from `startedAt`, counted by the system) or, when the bot needs you, a Review button that opens the conversation.

## Levels

Which alerts arrive is chosen per computer, on each device, with a bot's own override. The host alone decides (`host/src/remote/push.rs`, `allows_alert`); clients only store their pick and look it up.

| News | All | Important | Only when needed |
| --- | --- | --- | --- |
| Questions, approvals, sign-ins, plan start, the 2-hour reminder, workflow reviews, failures | send | send | send |
| A reply to the user's message in the bot's chat or a group, the bot's report of work done for them, a workflow's Notification node | send | send | skip |
| A thread's reply or report (`thread`: its news waits in the thread; requests for input and failures still arrive), a routine's result, a follow-up, the watchdog, the bot going on after a thread answered it or a [conversation settled](../features/conversations.md#conclusions) (another bot's answer below Allow among them; at Allow it alerts as a reply), a group member speaking unasked | send | skip | skip |

- **Off** is the device's own: a phone unregisters (`unregisterDevice`), a desktop or terminal shows nothing.
- **Skip** means no alert reaches the phone or notification center. A filtered registration can still contribute a ticket without content to a mixed batch so the relay can suppress an earlier registration for the same phone. The relay discards alerts marked silent by older hosts. The level does not change dots, badge counting or Live Activities. The iPhone refreshes its badge from encrypted alerts and app sync. After resolving a card on another device, the count may lag until the next delivered alert or sync.
- A phone sends its level with `registerDevice` (`level`: `all`, `important`, `needed`; left out, `all`, for apps from before levels). A phone that hasn't picked a level for a computer sends `important`, and so does a terminal UI that hasn't picked one; a desktop starts at Off.
- A bot may set `notificationLevel` (**Follow device** by default): it replaces every device's level for that bot and its threads. A device set to Off wins over it, and so does the bot's **Notifications** switch, which wins over the level.
- A host that has all this says `notificationLevels: true` in `hello`; with an older one, a phone keeps the on/off switch and a desktop shows every alert unless Off.
- A login, app or key request card sends no alert of its own: the turn that raised it alerts **Response needed** instead of **Task complete**, so it arrives at every enabled level.

## Desktop app

The desktop app shows the same alerts as system notifications, off until the user picks a level (a phone paired to the same computer gets each as a push, so both on alert twice): Settings → General → System → Notifications, saved in the main process's preferences (`notificationLevel`). `push::notify` sends each alert that passes the bot's `notify`, hidden, who-started-the-thread and throttle checks as a live-only `alert` event (`{"type": "alert", "alert": {botId, kind, title, body, ours, rings, workflowId?, threadId?}}`, no rev, so no catch-up replays it), whether or not a phone is connected; `ours`, also in a push, names [the host's own words](../guides/localization.md#what-the-computer-says); `rings` names the levels that receive it, the bot's own already applied, and the events stream drops the event for `client=ios|android`. The chat window's store for each computer (`bot-sync.ts`) passes it on unless that bot's chat is on screen in a focused window, and the main process (`main/notifications.ts`) shows it only when `rings` has its level; a click (`openAlert`) opens the workflow when the alert carries `workflowId` (a workflow step's alert; `ChatSplitView` opens its page), a thread when it carries `threadId`, and otherwise the bot's chat. The terminal UI toasts the same event at its own level, set in the command palette (**Notifications**, Important by default, kept in the data folder). Analytics: `notification_level_set`, `desktop_notification_opened`, and the host's `alert_pushed`; one the system fails to show goes to error tracking (`NotificationFailed`, once per run and failure), except one Windows settings turned off (`0x803E0111`, `0x803E0114`): that sends `notifications_blocked` and the Notifications row in Settings says Windows notifications are off, with a button that opens Windows Settings, until a toast shows again (`notificationsBlocked` in the main process's preferences). iOS and Android show their own permission state in their Settings (**Off in Settings**); the terminal UI's toasts are drawn in the terminal and need no permission. On Windows the app sets its AppUserModelID to the installer's `appId`, which the toast needs.

## Responsibilities and privacy

```mermaid
flowchart LR
    H[Host: bot events and private summary] -->|sealed alert or status-only activity| W[relay/ APNs Cloudflare Worker]
    W --> A[Apple APNs]
    A --> N[iOS Notification Service Extension]
    N -->|decrypt locally| B[Notification banner]
    A --> K[ActivityKit]
    K --> L[Lock Screen and Dynamic Island]
```

- `host/` owns event meaning, device tickets, task state and notification encryption.
- `relay/` holds the APNs signing key, opens opaque tickets and selects the APNs environment/topic. It has no notification decryption key.
- `cloud/` handles accounts and the encrypted connection. It is a separate service from the APNs Cloudflare Worker; no new Durable Object or D1 table is needed for this change.
- The notification extension decrypts the title, optional subtitle and body using the account context's shared Keychain key. This is local work and does not require a network fetch. [Apple notification content modification](https://developer.apple.com/documentation/usernotifications/modifying-content-in-newly-delivered-notifications)
- The extension then turns the alert into a communication notification (`INSendMessageIntent`) so the banner shows the bot's avatar instead of the app icon. A group alert carries the speaking member (`from`, sealed with the text) and shows as a group conversation: the group's avatar and name, with the member as sender. The sealed alert carries `faces` (name, shape and color of the chat, its first two members and the speaker, a group's bots on [other computers](../features/groups-across-computers.md) included once they were allowed there), so a bot created while the app was closed still gets its avatar; alerts from an older host fall back to the widget snapshot in the App Group, and a bot in neither keeps the plain banner. Needs the app's Communication Notifications entitlement and `NSUserActivityTypes: INSendMessageIntent`. [Apple communication notifications](https://developer.apple.com/documentation/usernotifications/implementing-communication-notifications)
- The app icon badge is off by default: Settings → Notifications → *Needs-you count on app icon* (`iconBadgeEnabled` in the App Group, read by the app and the extension); while off, the app sets 0 and the extension sends 0. When on, it is the number of cards waiting on the user (the amber [notification dots](notification-dots.md)) across every computer's roster, hidden bots left out but the box of threads without a bot counted; unread messages never count. The app sets it whenever the roster changes, each time it comes to the foreground, and when the switch flips; while it is closed, the sealed alert carries `waiting` (the sending computer's total; `unread`, the old count, stays for older apps and is never read: an alert from a host without `waiting` leaves the badge as it is), the extension keeps each computer's latest one in the App Group (`pushedWaiting.<computer>`, one key per computer so the app and the extension never write over each other's; the app drops a computer's once this connection's catch-up has finished, as the host's `hello` counted it, and counts the others' alerts in place of their cached rosters) and adds the snapshot's counts for computers that sent none. A chat read on another device lowers the badge only at the next alert or when the app opens. Android has no app-wide count: its launcher badge follows the alerts themselves, so the app clears a chat's alert once the roster shows it dealt with (seen the next time the app is connected, whether it was read on this phone or elsewhere): a reply once the chat has nothing unread, a question once neither the bot nor one of its background tasks waits on it. A failure never counted unread, so its alert stays. A thread's alert has its own slot (tagged by the thread, so its bot's chat and its other threads keep theirs) and goes with the thread's row dot: once seen on any device, a question's once its card is answered.
- ActivityKit renders both Lock Screen and Dynamic Island. A separate Dynamic Island Cloudflare Worker or event API is unnecessary. APNs updates use a dedicated activity token, not the normal notification token. [Apple ActivityKit push updates](https://developer.apple.com/documentation/ActivityKit/starting-and-updating-live-activities-with-activitykit-push-notifications)

Remote activity content contains only `status`, empty `activity`, and `startedAt`. During a voice call the app also sets `call`, `callStartedAt` and `callMuted` locally (the call's layout with its mute and end buttons) ([the call outside the app](../features/voice-call.md#the-call-outside-the-app)); the computer never sends them, so a remote update drops them and the app puts them back, and the app doesn't end the activity while the call lasts. Foreground app updates may show the current step from the encrypted connection; a remote update clears that free text. Both read how the bot stands outside its chat (`bot.outside`, [work](../features/work.md#outside-the-chat)), not the chat's own status: the app's update shows the roster's line (`Needs you`, the chat's activity, or `2 working · 3 waiting`), and a push carries the status only, never that line. The widgets and the avatar's mood follow the same status. Android's ongoing notification (Live update) does the same from `TaskFeed.kt`: the line while the app runs, the status alone from a push. The notification service extension is not an ActivityKit decryption stage. The UI therefore does not promise private task summaries in background Live Activities. Bot identity and its deep link are set locally when starting the activity.

## Registration and lifecycle

1. iOS registers its APNs token with `POST /register` using `kind: alert` and its build environment.
2. The Cloudflare Worker returns an AES-GCM ticket. The phone sends it with its X-Wing push public key (post-quantum, [§6.7](../reference/remote-relay.md#67-推播封裝host--apns--手機)) and account context to `registerDevice` on the host. An app updated to 2.58.1 makes that key itself and registers it on its next connection; a ticket still holding an older app's X25519 key gets only the generic text.
3. Registration atomically replaces previous alert tickets for that device identity. Delivery also selects only the latest stored ticket per device, so existing duplicate rows cannot fan out before that phone reconnects. Randomized tickets must not accumulate, retain obsolete keys or generate duplicate notifications.
4. Sending a task starts an ActivityKit activity with `pushType: .token` in the local Sending state (Waiting for your computer when it goes to the mailbox); bot updates that aren't work yet don't end it. The phone registers each activity token using `kind: liveactivity`, then calls `registerActivity` for the bot.
5. Activity registration replaces the previous ticket for this device and bot. The app retries registration up to three times and reattaches token observers after reconnect/relaunch. Cancellation stops retries.
6. The host sends current state after registration, including terminal state if the task already finished. An idle bot with an unanswered main-chat user message waits for its actor to start rather than reporting immediate completion.
7. Status transitions send updates; idle/error sends an end event preserving that status and removes the activity tickets. The group view follows its member runtime using the existing group state logic.
8. App-local updates set a 15-minute stale date. Remote updates now do the same. A long task with no status transition may become stale; this is an honest “Update delayed”, not an assertion that its process stopped.

An existing activity can receive background APNs updates. Automatically starting activities for tasks initiated elsewhere is not enabled: that requires a separate push-to-start token flow and product preferences. Home Screen widgets keep their existing WidgetKit refresh scheduling and do not become real-time feeds through this change.

## Cloudflare Worker contract

Alert kinds are `done`, `needsInput`, and `failed`.

Hosts submit an event's alert requests in registration order to `POST /push-batch` as `{ "notifications": [<push request>, ...] }` (1–256 entries). The Cloudflare Worker decrypts the tickets and sends only the last request for each physical APNs destination, environment and token kind. It returns indexed statuses; superseded tickets and HTTP 410 results are forgotten by the host on its next push operation. Superseded identities also lose their older ticket rows so they cannot reappear on the next event. This requires no new database, no plaintext notification content, and no change to the ticket encryption scheme. Live Activity updates continue using `/push` because each activity has its own token.

 The public APNs alert always has title `Codync` and a useful fallback sentence. The encrypted payload carries the private fields. `mutable-content: 1` requests extension processing. The public routing fields are `botId`, `computerId`, `ctx` and, for a thread's alert, `threadId` (a tap opens that thread); `thread-id` is `<computerId>:<botId>`, or `<computerId>:<threadId>` for a thread's alert.

Live Activity requests carry:

```json
{
  "ticket": "<opaque activity ticket>",
  "liveActivity": {
    "event": "update",
    "timestamp": 1790500000,
    "staleDate": 1790500900,
    "contentState": {
      "status": "needsInput",
      "activity": "",
      "startedAt": 812192700
    }
  }
}
```

`contentState.status` keeps the words hosts before 2.57.0 used (`idle`, `working`, `needsInput`, `error`; the bot's own `status` says `needsYou` and `failed` since then): the Cloudflare Worker serves every host version and refuses a word it doesn't know.

`timestamp`, `stale-date`, and `dismissal-date` use Unix seconds. `startedAt` uses Swift Date's 2001 reference epoch. The Cloudflare Worker preserves the host event timestamp rather than replacing it with delivery time. Older hosts that omit it use Cloudflare Worker receipt time.

- Topic: `com.pokai.Codync.ios.push-type.liveactivity`; push type: `liveactivity`.
- Working updates use APNs priority 5; input requests and end events use 10.
- Updates set `stale-date`; ends set `dismissal-date` to event time plus 60 seconds. Expiration follows that deadline. Ordinary alerts expire after one hour.
- Invalid environment, kind, activity event, state or dates return 400. Remote activity free text is rejected. Alert custom data cannot overwrite `aps`; alert payloads larger than 4096 bytes return 413.
- Unregistered/bad device tokens return 410. Provider signing-token errors remain delivery errors and do not invalidate a device ticket.

Host delivery is currently best effort with a 10-second request timeout. There is no durable delivery queue or delivery receipt from iOS; a successful APNs response does not prove display. Second-resolution timestamps also do not provide a unique run identifier. Durable retries and activity identities per task would need a follow-up protocol change; this implementation does not claim exactly-once or guaranteed ordered delivery.

## Why only “Done” appeared

The previous public fallback was literally `Codync / Done`. Any missing `sealed`, `ctx`, inaccessible shared key, failed authentication or extension packaging problem kept that fallback. Device verification reproduced a more specific cause: five authorized device identities pointed to this phone. One current identity decrypted the completion normally; four obsolete identities produced generic fallbacks for the same event. The batched Cloudflare Worker path now selects the latest registration for the physical token across those identities.

Registration previously accumulated random tickets, including tickets with obsolete/missing push keys. Re-registering now removes those old records for the same device. The fallback itself now says “Your task is complete. Open Codync to read the result.” Failure and input requests have distinct fallback sentences.

For a phone that still shows fallback text:

1. Open the updated app and connect to the updated host so token/key registration completes.
2. Verify the installed app embeds `CodyncNotificationService.appex`, and the service principal class is the generated module's `NotificationService`.
3. Verify signed app and extension share the same expanded `CodyncKeychainGroup` and Keychain entitlement. Source plist equality alone does not verify a signed installation.
4. Inspect device logs for categories `Push`, `PushDecrypt`, and `NotificationService`. They distinguish missing keys, Keychain failures, failed content authentication/decoding and fallback delivery without printing keys or message contents.
5. Test after the first unlock following a reboot. Keys intentionally use `AfterFirstUnlockThisDeviceOnly`; pre-unlock fallback is expected.

## Configuration and release checks

The APNs Cloudflare Worker uses the existing secrets `APNS_TEAM_ID`, `APNS_KEY_ID`, `APNS_SIGNING_KEY`, and `TICKET_KEY`; see the [relay deployment guide](../../relay/README.md). Keep `TICKET_KEY` stable across deployments. Rotating it invalidates every existing ticket. Tickets are bearer capabilities accepted by the Cloudflare Worker and must not be logged.

The app bundle is `com.pokai.Codync.ios`. App and notification extension share `group.com.pokai.Codync` and the expanded shared Keychain access group. `project.yml` embeds both extension targets and enables `NSSupportsLiveActivities`; no new entitlement is required by these changes. Confirm sandbox versus production against the signed provisioning profile, especially for distribution builds.

Deployment order: Cloudflare Worker → host → iOS. The optional encrypted subtitle remains compatible with clients that decode only title/body. New clients accept older encrypted payloads without subtitles. The new `failed` category requires the updated app for its custom action. Follow the repository's stop-old-process/relaunch rules when installing builds.

### Acceptance matrix

| Check | Expected result |
| --- | --- |
| Re-register twice with a new key | One alert ticket for that device, latest key retained |
| Rotate an activity token | One ticket for that device and bot; other bots/devices unaffected |
| Task succeeds in background | Decrypted bot title, status subtitle, result excerpt; activity ends |
| Task fails in background | Failure alert and error activity; no success checkmark |
| Permission requested | Review action opens scoped conversation; activity stays live |
| Stop receiving state updates | Stale UI hides the old foreground step |
| Reopen app with an active activity | Token observer resumes and registration retries on transient failure |
| Wrong key / signed extension missing access | Readable generic fallback and a diagnostic log |
| Provider credentials expire | Device ticket is retained for credential repair |
| Cloudflare Worker receives private activity text / oversized alert | Rejected before APNs |

Local tests cover payload generation, error classification, request validation, ticket replacement, Swift payload decoding and crypto vectors. The Debug diagnostics below check extension execution and background ActivityKit delivery on a device. Focus behavior, pre-first-unlock behavior, action navigation and OS-driven token rotation still need separate acceptance scenarios.

### Debug push diagnostics

For repeatable Debug-only acceptance, launch the app with `CODYNC_PUSH_VERIFY_BOT` set to the temporary test bot ID. The console's `CODYNC_PUSH_VERIFICATION` line reports only that bot's delivered notifications, current activities and authorization state. It does not expose keys, tickets, account IDs or other bots' notifications. Release builds do not include this diagnostic.

Set `CODYNC_PUSH_CLEAR_TEST_NOTIFICATIONS=1` alongside the Debug verification bot ID to remove only that bot's delivered test notifications after reporting them.
