---
description: Read before you add, change or delete a Playwright spec or a Maestro flow.
---
# Writing and changing tests

- A changed flow that Playwright or Maestro can express gets its spec or flow in the same change. Each changed flow names the tool that covers it.
- Add or update only the tests for the flows this change touches. Leave every other test alone.
- Editing an existing test needs a reason that matches the behavior the change says it changes. List each such edit and its reason in the e2e report. When no such reason exists, the failing test found a regression: fix the code, not the test.
- Computer Use never runs two tasks at once. Playwright and Maestro can run beside it on separate hosts.
- Report every check that didn't run and why.

| When you | Read |
|---|---|
| Write or fix a Maestro flow or an Android instrumented test | [Maestro flows](writing-tests/maestro-flows.md) |
| Write a Playwright spec | [What a spec leaves and finds](desktop/spec-state.md) |
| Add a wait | [Flaky tests](flaky.md) |
| Want to know how a changed test is repeated in CI | [Burn-in](burn-in.md) |
