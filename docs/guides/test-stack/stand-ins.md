---
description: Read before you test a screen that needs a coding agent, or when a run fails because it refused to download a real one.
---

# Stand-in agents

Some screens need an agent the host knows by name: an agent's sheet in Extensions, its sign-in terminal, its [login profiles](../../features/login-profiles.md). A scripted agent on a custom command (the `echoBot` kind) can't reach them, and the real agents on the computer must not be signed in and out by a test: repeated automated sign-ins can get an account banned by its provider. So an e2e sandbox runs stand-ins of real agents' CLIs.

**How it works.** The host finds an agent by its CLI's name on `PATH`. `npm run dev -- --cdp` puts `host/tests/fixtures/bin` first on the sandbox host's search path, ahead of the login shell's `PATH` too (`CODYNC_PATH_FIRST`, set by `apps/desktop/tools/dev.mjs`), so a script there named like an agent's CLI is that agent for this host: listed as installed, signed in by the host's own sign-in command, started by the host's own ACP command. Nothing in the host knows about the stand-ins, so a spec on one runs the same code a real agent does. Only a `--cdp` sandbox has them: a sandbox started without the flag, Codync Dev and every released build see the computer's real agents only. On Windows not even a `--cdp` sandbox has them: they are scripts started by their `#!` line, which Windows doesn't read, so `dev.mjs` leaves them off the host's search path there.

The one stand-in kept there is `host/tests/fixtures/bin/devin`, for the Devin CLI: an agent whose account login profiles sign in in a terminal and keep the login as a file in the profile's folder. What each of its commands does, and how to try one by hand, is in [`host/tests/fixtures/bin/README.md`](../../../host/tests/fixtures/bin/README.md).

**Limits.** The stand-ins are Python scripts started by their `#!` line: they don't run on Windows, where `dev.mjs` doesn't add them and the spec is skipped. In a `--cdp` sandbox Devin shows as installed, and a real Devin on the computer is hidden behind the stand-in. Start the sandbox without `--cdp` to use the real one.

**Adding one.** The steps are in the same [README](../../../host/tests/fixtures/bin/README.md#adding-a-stand-in): pick the catalog agent whose sign-in and login storage match the screen under test, name the script after its CLI, and add its row to the README's table.

| When you | Read |
|---|---|
| Need which specs and flows run on one, or bring their own | [What runs on them](#what-runs-on-the-stand-in-agents) |
| See a run fail for a refused real agent | [No real agent downloads](#no-real-agent-downloads), [no message to one installed](#no-message-to-an-installed-agent) |

## What runs on the stand-in agents

**What runs on it.** `e2e/login-profiles.spec.ts` (with `fallback-resend.spec.ts` and `agent-switch-sign-in.spec.ts`, through `signedInAccount` and `finishStandInSignIn`), in the whole suite every time: Add account opens the sign-in terminal and leaving it signs nothing in; the row's Sign in finishes the sign-in and the row reads Signed in; a bot on the login profile answers from it; the bot's settings move it back to the default login and its fallbacks follow; an API key login profile gets its keys from its sign-in card and its key form; and each login profile is removed once no bot uses it; a bot moved off a signed-out login profile from its model chip has its sign-in card cancelled; and a message waiting for a limit goes out early when the signed-out login profile that refused it is signed in, not when a check finds its agent signed in.

`e2e/many-models.spec.ts` gives a login profile 1,200 models: the model panel lists them all, and one whose settings weren't read in time is picked and answers.

`e2e/stale-sign-in-cards.spec.ts` has a bot fall back to a login profile nobody signed in: that fallback's sign-in card is cancelled once the bot's own agent answers again, or once the fallback is taken off the bot's list. Moving a bot to a login profile that is signed in cancels the card its routine left, and the routine waits no more.

`e2e/model-providers.spec.ts` has an API key login profile list models of two providers (`STAND_IN_PROVIDERS`): each provider heads its own, and the chip names the provider only where the name alone doesn't tell.

`e2e/opencode-logins.spec.ts` signs three accounts in while another OpenCode is open. It brings its `opencode` itself, as the specs under *Stand-ins a spec brings* do (`host/tests/fixtures/sign_in_opencode.py`, in a home of the spec's own), and waits until the host finds it before it adds a login.

A spec that needs a stand-in asks for it with `standInAgent` (`e2e/sandbox.ts`), which skips the spec on Windows (`NO_STAND_INS`), and elsewhere checks the agent's `path` in `hello` is the script and fails with the command to start the sandbox when it isn't.

**Stand-ins a spec brings.** Five specs write a stand-in of their own into `host/tests/fixtures/bin` and remove it when they end: `e2e/folder-trust.spec.ts` a `cursor-agent` (`host/tests/fixtures/trust_agent.py`; `apps/maestro/folder-trust-setup.mjs` does the same for the phones' flow), `e2e/codex-mode-mid-turn.spec.ts` a `codex` that lists Codex's modes and takes no session into a section, beside a bot on the scripted `codex_shell.py`, `e2e/side-question-turbo.spec.ts` an `agy` (`host/tests/fixtures/turbo_agent.py`), on which an Antigravity bot's `/side` question asks nothing in Turbo and asks on a card in Default, `e2e/fallback-provider-limit.spec.ts` an `opencode` (`host/tests/fixtures/relay_agent.py`) that answers as the login it runs on, and `e2e/provider-variable.spec.ts` one that answers as the provider's key it was given (`apps/maestro/provider-variable-setup.mjs` does the same for the phones' flow). All but the first wait until the host finds theirs before they make a bot, and the `agy` one skips where the OS sandbox can't hold the agent.

`e2e/agent-source.spec.ts` writes an `opencode` there too, one that answers only its version, a 1.x and then a 2.x, for what the agent's sheet says Codync runs; it waits until the host finds it.

`e2e/changed-keys.spec.ts` writes a `gemini` there that answers with the key it was started with (`host/tests/fixtures/keyed_agent.py`), and an `opencode` whose provider refuses a wrong one; it waits until the host finds each before it makes a bot.

**Phones.** A phone paired with a `--cdp` sandbox (as `after-code-change` pairs them) sees the stand-in Devin as installed too. The Maestro flow `apps/maestro/login-profiles.yaml` (tag `agents`) gives each phone an agent whose accounts sign in in a terminal: the iPhone the first in the host's list, which is a real agent on the computer (Claude Code when it is installed), and Android the last, which in such a sandbox is the stand-in Devin. Where Devin is the only one, as on CI's runners, Android gets none: the flow passes there in 0.3 s with nothing checked (run 52950849011, 2026-12-31). The flow adds its login profiles through the host API and never opens a sign-in, so neither half signs an account in; the iPhone's half still runs on the real agent's CLI. `apps/maestro/changed-keys.yaml` (tag `agents`) edits the key of an API key login profile of Devin's (`STAND_IN_KEY`), which the bot's next answer names.

**Not on a stand-in.** `e2e/usage-logins.spec.ts` (the limits per login) runs the computer's real Claude Code, and skips itself without it: the host reads the default login's limits with `claude -p /usage`, and runs the CLI's own checks on an empty throwaway login profile, which the spec marks signed in through the host's store. It never opens a sign-in.

## No real agent downloads

**No real agent downloads.** A `--cdp` sandbox's host refuses every real agent's registry build (Download, npm or uvx) and install script (`CODYNC_REFUSE_REAL_AGENTS`, set by `dev.mjs` to `refused-real-agents.log` in the sandbox folder; `host/crates/agent/src/real_agents.rs`): a build counts as not on the computer, and starting one fails with an error naming the agent and is noted in that file. The host waits for the append to finish before returning the refusal so the reporter can read it immediately. A log error warns and still blocks the install.

The run's reporter (`e2e/real-agent-guard.ts`) then fails the whole run, naming each spec and agent (`e2e/thread-settings.spec.ts:8 › …: kimi-code registry build`), even when the spec itself passed.

A spec that needs an agent Codync knows by name (Kimi Code's sign-in card, a Factory Droid fallback) gives its bot a scripted agent's command (`fixtureCommand`) or a stand-in: a bot with its own command runs that, and a new bot's sign-in check never starts the agent's CLI or downloads its build ([agent sign-in](../../features/connector-credentials.md)).

CI's desktop sandboxes refuse too, and its phones' host (`tools/ci-e2e-host.sh`) runs on a runner with no agent to refuse; the [upstream agents](upstream-agents.md) check starts its own hosts, without the variable, and installs what it runs.

## No message to an installed agent

A `--cdp` sandbox's host starts no agent CLI installed on the computer to work on anything: a bot's or thread's turn, a side question, a background job (naming, dreaming). Only a bot's own command and the stand-ins in `CODYNC_PATH_FIRST`'s folders start (`real_agents::check_cli`, asked by `resolve_candidate` in `host/src/agent/bot/launch.rs`, which every one of those goes through). It reads the command about to run, not where the host looked the CLI up, so a stale lookup can't send a test's words to the account a person is signed in to. A refusal is an error in the bot's chat, a line `<agent> installed CLI` in `refused-real-agents.log`, and a failed run. `host/tests/stand_in_agents_e2e.rs` checks it. A CI runner has no agents installed, so there such a spec sees an agent that isn't set up instead: this fails only where there is one.

So a spec or flow whose bot gets a message gives it a scripted agent's command or a stand-in. A thread without a bot names its agent and has no command, so it runs on the stand-in Devin (`apps/maestro/thread-own-folder.js`). The checks that give an agent nothing to do still start the installed CLI: a chat has the installed CLI read the model list ([what a real agent on a test host reaches](real-agents.md#what-a-real-agent-on-a-test-host-reaches)).

**The phones' flows.** `tools/maestro-run.mjs` starts no flow on a sandbox without `--cdp`, whose host would send the flow's messages to the real accounts. On a `--cdp` one it fails the run when the host refused an agent, naming the flow, even when every flow passed, since many never look at the answer (`tools/maestro-real-agents.mjs`); the runs after it still go, and the command exits non-zero at the end. `--results` still notes such a flow as passed. A refusal goes to the flow that ends next, so with two phones on one host it can be the other phone's. A refused Install doesn't count: `agent-install.yaml` taps one. A bare `maestro test` checks neither. On a CI runner, with no agent installed, only a flow that waits for its bot's answer fails.
