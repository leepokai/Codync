---
description: Read when the own-host job or replace-old-host.spec.ts fails, where the Windows app replaces an older host.
---
# The app's own host on Windows

**The app's own host** (`e2e/own-host/`, the `own-host` job, Windows only): a sandbox starts its host itself (`CODYNC_PORT`), so the app's host check never compares builds there. `replace-old-host.spec.ts` runs the app as a user does, on Codync Dev's own port and data folder: it starts another build of the host (a copy elsewhere, its hash changed) through its service runner but without the sign-in entry, as security software leaves it, starts the app, and checks the app replaces it with its own (`other_build` in `src/shared/host-setup.ts`) and attaches. It runs off the dev cloud with its analytics marked as a test machine's, as a sandbox does. The app has a minute to say it's running: until #1275 it waited out `codync-host install`'s 2-minute limit, because the service runner held the pipes the app reads. It installs Codync Dev's service over whatever the computer has, so it skips itself outside CI and outside Windows, and the main suite's config leaves its folder out (`own-host/playwright.config.ts` runs it).
