---
description: Read before you change a spec or flow about login profiles, model lists, folder trust or side questions.
---
# What runs on the stand-in agents

**What runs on it.** `e2e/login-profiles.spec.ts` (with `fallback-resend.spec.ts` and `agent-switch-sign-in.spec.ts`, through `signedInAccount` and `finishStandInSignIn`), in the whole suite every time: Add account opens the sign-in terminal and leaving it signs nothing in; the row's Sign in finishes the sign-in and the row reads Signed in; a bot on the login profile answers from it; the bot's settings move it back to the default login and its fallbacks follow; an API key login profile gets its keys from its sign-in card and its key form; and each login profile is removed once no bot uses it; a bot moved off a signed-out login profile from its model chip has its sign-in card cancelled.

`e2e/many-models.spec.ts` gives a login profile 1,200 models: the model panel lists them all, and one whose settings weren't read in time is picked and answers.

`e2e/model-providers.spec.ts` has an API key login profile list models of two providers (`STAND_IN_PROVIDERS`): each provider heads its own, and the chip names the provider only where the name alone doesn't tell.

A spec that needs a stand-in asks for it with `standInAgent` (`e2e/sandbox.ts`), which skips the spec on Windows (`NO_STAND_INS`), and elsewhere checks the agent's `path` in `hello` is the script and fails with the command to start the sandbox when it isn't.

**Stand-ins a spec brings.** Two specs write a stand-in of their own into `host/tests/fixtures/bin` and remove it when they end: `e2e/folder-trust.spec.ts` a `cursor-agent` (`host/tests/fixtures/trust_agent.py`; `apps/maestro/folder-trust-setup.mjs` does the same for the phones' flow), and `e2e/side-question-turbo.spec.ts` an `agy` (`host/tests/fixtures/turbo_agent.py`), on which an Antigravity bot's `/side` question asks nothing in Turbo and asks on a card in Default. The second waits until the host finds its `agy` before it makes a bot, so a real Antigravity never runs, and skips where the OS sandbox can't hold the agent.

**Phones.** A phone paired with a `--cdp` sandbox (as `after-code-change` pairs them) sees the stand-in Devin as installed too. The Maestro flow `apps/maestro/login-profiles.yaml` (tag `agents`) gives each phone an agent whose accounts sign in in a terminal: the iPhone the first in the host's list, which is a real agent on the computer (Claude Code when it is installed), and Android the last, which in such a sandbox is the stand-in Devin. The flow adds its login profiles through the host API and never opens a sign-in, so neither half signs an account in; the iPhone's half still runs on the real agent's CLI.

**Not on a stand-in.** `e2e/usage-logins.spec.ts` (the limits per login) runs the computer's real Claude Code, and skips itself without it: the host reads the default login's limits with `claude -p /usage`, and runs the CLI's own checks on an empty throwaway login profile, which the spec marks signed in through the host's store. It never opens a sign-in.
