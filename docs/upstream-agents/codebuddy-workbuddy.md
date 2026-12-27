---
description: Read when a bot on CodeBuddy or WorkBuddy misbehaves, or before you change or drop what Codync works around in it.
---

# CodeBuddy and WorkBuddy

Rules: [README](README.md).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| A failed prompt is `stopReason: "refusal"` with the error in `_meta["codebuddy.ai/errorMessage"]` | `host/crates/agent/src/acp/codebuddy.rs`: turned back into an error (`host/src/agent/bot/turn.rs`, `host/src/chat/oneshot.rs`) | none | A JSON-RPC error |
| WorkBuddy's `session/new` succeeds with no token | `host/crates/agent/src/backends/workbuddy.rs`, `host/src/agent/auth.rs`: asks `_codebuddy.ai/getUserInfo` | none | `session/new` fails when signed out |
| WorkBuddy's sign-in logs out a saved session, and that logout cancels the login it just started | `host/crates/agent/src/backends/workbuddy.rs`: moves `{id}.info` aside first, puts it back when the sign-in saved no new one, else deletes it with the copies older versions left; one a host that died during a sign-in left aside is settled by the next sign-in | none | Signing in over a saved session works |
| WorkBuddy sends `tool_call` twice for one `toolCallId`: first as its arguments start streaming (`status: in_progress`, title `Bash`, empty `rawInput`), then again once they're complete (seen by the [upstream check](../guides/test-stack/upstream-agents.md) on 2026-11-24) | `host/src/agent/bot/updates.rs` (`tool_running`): a `tool_call` for a call that hasn't ended updates its card, for any agent; before, the first card stayed stuck at in progress beside the finished one. A second card for one call is counted as `tool_card_repeated` | Not reported yet | Keep: it is one check, and costs nothing for an agent that sends each call once |
| A finished WorkBuddy command carries its output only in `rawOutput`, not in `content` (seen on 2026-11-24) | **Not patched**: the finished card shows no output. `rawOutput` has no fixed shape in ACP, and WorkBuddy can't be run in CI to read its own (it comes only inside the macOS and Windows desktop app) | Not reported yet | WorkBuddy sends the output as `content`, or the host reads `rawOutput` |
| WorkBuddy 5.9.x encrypts the `{id}.info` its app saves, with a key it hands only to the CLIs it starts itself: one Codync starts reads `missing-key` and is signed out until the user signs in from Codync, and again once the app rewrites the file ([#369](https://github.com/leepokai/Codync/issues/369), from the reporter's logs; not reproduced here) | **Not patched**: the CLI needs a login of its own. Its docs list `CODEBUDDY_CONFIG_DIR` ("custom location … to store configuration and data files") without saying whether the login moves with it ([environment variables](https://www.workbuddy.ai/docs/cli/env-vars), read 2026-12-27); asked in the issue. The key isn't reverse-engineered | Not reported yet | Someone with 5.9.x confirms a separate login, and Codync starts the CLI on it |
| The desktop app ships only the lite bundle; `--acp` alone exits at once | `host/crates/agent/src/backends/workbuddy.rs`: `CODEBUDDY_FORCE_LITE_WB_BUNDLE=1`, `--serve --acp` | none | The app ships an ACP bundle |
