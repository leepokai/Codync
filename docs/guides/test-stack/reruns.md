---
description: Read before you rerun a red CI job, or when the merge gate lists infra_failing or earlier_failures.
---
# Downloads and reruns

A failed download is retried inside its own step, and only a download: `tools/ci-gradle.sh` runs `android.yml`'s Gradle build again (three tries, a minute and then two apart, with `--refresh-dependencies`) only when its log says a dependency download failed (Maven Central's HTTP 429 to GitHub's runners), never after a failed test, lint or compile; `android-e2e.yml` installs the emulator and its system image in a step of its own, three tries a minute apart, before the emulator runner.

A job whose first failed step only downloads or installs, or whose annotations say a download failed, is infrastructure: `tools/pr-gate.py` lists it in `infra_failing`, and that is the one failure a rerun (`gh run rerun --job <job>`, the job `infra_failing` gives) may clear.

Every other red job, a flaky test and a lost runner included, is a test failure: its root cause is fixed, or shown to fail on `dev` too, never rerun to green; the one exception is a slow job of a pull request's final run, which the gate reruns once by itself to tell a flaky failure from a real one ([flaky or real](../pr-loops.md#the-outer-loop-final-gate)).

A rerun hides an attempt's failures from the pull request's checks, so the gate also lists them in `earlier_failures` with their kind.

A check cancelled because a newer run took its place (a pull request opened, then edited, starts two) holds nothing once the same check has succeeded in that newer run on the same head, or was skipped there and the whole run succeeded (a skipped check alone holds nothing either); any other cancelled check still counts as failed, and a newer success never covers a failure. The exceptions are *PR validation* ([what it checks](../issue-pr-review.md)) and *Repository lint* ([its line in the description](../user-docs.md#the-check)), `READS_TEXT` in `tools/pr-gate.py`: they read the pull request's title and description, so their newest run on the head is the one that counts, over an older failure too.
