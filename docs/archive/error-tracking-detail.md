---
description: Read before you add detail to an error report, to see what each step costs in privacy and which are built.
status: built
updated: 2026-12-28
---

# Error tracking detail

**Now:** [usage analytics](../features/analytics.md#error-tracking) says what a report carries, [iPhone crash tracing](../guides/iphone-crash-tracing.md) how to read an iPhone's.

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)
- [What was missing](#what-was-missing)
- [A. More detail without changing the promise](#a-more-detail-without-changing-the-promise)
- [B. Scrubbed messages (changes the promise)](#b-scrubbed-messages-changes-the-promise)
- [C. A problem report the user sends (changes the promise, with consent)](#c-a-problem-report-the-user-sends-changes-the-promise-with-consent)

## Goal

A production error can be acted on without asking the user. The [triage of 2026-10-19](../investigations/posthog-errors-2026-10-19.md) prompted this: two of its eleven findings stayed unexplained for lack of detail. Done for the largest gap: an iPhone crash shows function, file and line, and every error the steps before it.

## Decided

- 2026-10-19: A1 and A2 first. Why: the largest gain (readable iPhone crashes, the steps before every error) without changing the public promise that an error's message is never sent.
- 2026-10-19: The dSYMs are uploaded by a GitHub workflow after *Submit iOS*, not by an Xcode Cloud script. Why: the secret stays in GitHub, and an older version can be uploaded by hand.
- 2026-10-19: Of the steps that change the promise, C (a report the user sends) comes before B, and only if a bug needs a message to be understood. Why: C has the person's explicit consent.
- 2026-10-19: Avoid B, scrubbed messages. Why: messages from agents and the OS can carry a user's content in shapes a scrubber misses.
- 2026-11-17: A known runtime panic sends the fixed start of its message (`RUNTIME_PANICS`). Why: it names the failure (the system refusing to start a thread) without any of its details.

## Parts

| Part | State | Pull request |
|---|---|---|
| A1. iPhone frames symbolicated by PostHog (2.19.2) | built | `47d5603df9` |
| A2. Sessions (2.19.2) | built | `47d5603df9` |
| The fixed start of a known runtime panic | built | `88c89b4a27` |
| A3. Context properties on `$exception` | dropped | not in the recommendation, and not taken up |
| A4. Host frames | dropped | the most work for the least gain |
| B. Scrubbed messages | dropped | decided against |
| C. A problem report the user sends | dropped | no bug has needed it on record |

## Open decisions

None.

## Not doing

- Error messages, scrubbed or not: the promise on the privacy page stands.
- Host frames: a panic already carries its file and line. If the panic site isn't enough one day, A4 below says how.
- *Report a problem* in the apps: full detail with consent, but UI in every client. Worth taking up again when an error can't be understood without its message.

## What was missing

| Client | What an error report carries | Gap |
|---|---|---|
| Host | Panic location (file and line) and a literal panic message, or the fixed start of a known runtime panic (`RUNTIME_PANICS` in `host/src/analytics/errors.rs`); release builds are stripped, so no frames | Which code path led there; any other formatted panic message (`failed printing to stderr: …`) is dropped |
| Desktop | Type, mechanism and readable frames (the renderer is built unminified) | A `DOMException` or a rejection has no stack, and no message is sent, so `NotFoundError` can't be placed |
| iPhone | MetricKit type, signal and code addresses, symbolicated by PostHog (A1) | — |
| Android | Type and frames (class, method, file, line) | — |
| All | The session it happened in (A2) | — |

The public promise (`web/app/privacy/page.tsx`, *Crash and error reports*) says an error's message
is never sent and paths are cut down to Codync's own files. Options A keep it; B and C change it.

## A. More detail without changing the promise

1. **iPhone frames symbolicated by PostHog** (built, 2.19.2). Send MetricKit frames as PostHog
   `apple` frames (`instruction_addr`, `image_addr` = `address − offsetIntoBinaryTextSegment`,
   `module`, `in_app`)
   with an event-level `$debug_images` list (`debug_id` = the frame's `binaryUUID`, `image_addr`,
   `type: macho`). Each release's dSYMs are uploaded from its Xcode Cloud archive by the *iOS
   dSYMs* GitHub workflow after *Submit iOS* (`tools/upload-dsyms.py`, `posthog-cli` on macOS,
   a personal API key with *error tracking write* as the `POSTHOG_CLI_API_KEY` secret), rather
   than from an Xcode Cloud script: the secret stays in GitHub and an older version can be
   uploaded by hand. PostHog then shows function, file and line for every iPhone crash. Only
   addresses and binary UUIDs leave the device. The new frames group iPhone crashes into new
   issues from 2.19.2 on.
2. **Sessions** (built, 2.19.2). A `$session_id` (UUIDv7, new after 30 minutes without events or
   24 hours, and on each launch of an app or start of the host) on every event lets PostHog's
   error page show the feature events that led up to an exception; an iPhone crash, reported on
   the next launch, goes in the session the crashed launch ended in. Those events are already
   sent; nothing new is recorded.
3. **Context properties on `$exception`.** The screen or sheet that was open, the call engine, the
   connection (direct or relay), the agent of the bot involved: catalog names, as other events carry.
4. **Host frames.** The same server-side symbolication for the host: capture instruction addresses
   and the binary's build ID on panic, and upload split debug info from the release workflow for
   macOS, Linux and Windows. The most work for the least gain (panics already carry their location).

## B. Scrubbed messages (changes the promise)

Send an error's message after removing paths, URLs, e-mail addresses, quoted strings, long tokens
and numbers. It explains most errors at a glance (`Requested device not found`, `Broken pipe`), but
messages from agents and the OS can still carry a user's content in shapes a scrubber misses. Needs
the privacy page and the four in-app analytics texts updated (listed in [usage analytics](../features/analytics.md)).

## C. A problem report the user sends (changes the promise, with consent)

A *Report a problem* action that shows exactly what will be sent (recent errors with messages, the
host log tail, versions) and sends it only when the person confirms. Full detail, explicit consent,
but UI in every client.
