---
description: Read before you repeat a host test, restart its host in one, or give it a time limit.
---
# Timing in host tests

Run host tests one at a time: never start a test binary several times in parallel, or several copies of the suite, not even to hunt a flake. Repeat it one run after another, a few times at most. On 2026-11-04 parallel repeats left about 200 `claude -p /usage` processes behind, using 55 GB on a 32 GB Mac, and froze it.

A host test that restarts its host waits for the turn to be over first (the bot's `status` is `idle`), not for its reply
to show: the reply shows a little before the turn's end is saved. On Windows `common::stop` kills the host at once, so one
stopped in between rightly resumes the turn and the agent gets a prompt the test didn't expect (`fallback_resend_e2e`,
flaky 11 times in a week on Windows alone, December 2026). A prompt in the fixture agent's log is no sign of the end
either: the agent writes it as the turn begins (`network_e2e`'s conclusion from a computer under `ask`, 24 times in a week).

A host test that cuts something short with a time limit checks what the limit reached, from the fixture agent's log. A
routine's limit counts its agent's start too, 2 s or more on a loaded Windows runner: `routine_retry_e2e`'s 2 s cut the
run off before its agent was up, and the retry after it too (14 times in a week, December 2026).
