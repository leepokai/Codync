---
description: Read when a test needs an agent the host knows by name, for its sheet, sign-in or login profiles.
---
# Stand-in agents

Some screens need an agent the host knows by name: an agent's sheet in Extensions, its sign-in terminal, its [login profiles](../../features/login-profiles.md). A scripted agent on a custom command (the `echoBot` kind) can't reach them, and the real agents on the computer must not be signed in and out by a test: repeated automated sign-ins can get an account banned by its provider. So an e2e sandbox runs stand-ins of real agents' CLIs.

**How it works.** The host finds an agent by its CLI's name on `PATH`. `npm run dev -- --cdp` puts `host/tests/fixtures/bin` first on the sandbox host's search path, ahead of the login shell's `PATH` too (`CODYNC_PATH_FIRST`, set by `apps/desktop/tools/dev.mjs`), so a script there named like an agent's CLI is that agent for this host: listed as installed, signed in by the host's own sign-in command, started by the host's own ACP command. Nothing in the host knows about the stand-ins, so a spec on one runs the same code a real agent does. Only a `--cdp` sandbox has them: a sandbox started without the flag, Codync Dev and every released build see the computer's real agents only. On Windows not even a `--cdp` sandbox has them: they are scripts started by their `#!` line, which Windows doesn't read, so `dev.mjs` leaves them off the host's search path there.

The one stand-in kept there is `host/tests/fixtures/bin/devin`, for the Devin CLI: an agent whose account login profiles sign in in a terminal and keep the login as a file in the profile's folder. What each of its commands does, and how to try one by hand, is in [`host/tests/fixtures/bin/README.md`](../../../host/tests/fixtures/bin/README.md).

**Limits.** The stand-ins are Python scripts started by their `#!` line: they don't run on Windows, where `dev.mjs` doesn't add them and the spec is skipped. In a `--cdp` sandbox Devin shows as installed, and a real Devin on the computer is hidden behind the stand-in. Start the sandbox without `--cdp` to use the real one.

**Adding one.** The steps are in the same [README](../../../host/tests/fixtures/bin/README.md#adding-a-stand-in): pick the catalog agent whose sign-in and login storage match the screen under test, name the script after its CLI, and add its row to the README's table.

| When you | Read |
|---|---|
| Need which specs and flows run on one, or bring their own | [What runs on them](stand-ins/specs.md) |
| See a run fail for a refused real agent | [No real agent downloads](stand-ins/no-downloads.md) |
