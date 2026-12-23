---
description: Read when the maintainer asks for a test of a real agent's sign-in.
---
# Real login tests

`e2e/login-profiles-real.spec.ts` is the one spec that opens a real agent's own sign-in: on Claude Code or Codex it adds an account, checks the sign-in terminal opens, leaves without signing in and removes the login profile. It is skipped unless it is asked for, so `npm run e2e` and `after-code-change` never run it:

```sh
cd apps/desktop
npm run dev -- --cdp                                          # the worktree's sandbox
CODYNC_E2E_REAL_LOGINS=1 npm run e2e -- login-profiles-real   # in a second shell
```

Run it only when the maintainer asks for a real login test. It needs Claude Code or Codex installed on the computer, and skips itself without.
