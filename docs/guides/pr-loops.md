---
description: Read when you ask what a pull request into `dev` goes through until it merges, which jobs run when, and who decides each step.
---

# Pull request loops: review, then the final gate

How a pull request into `dev` goes from open to merged: an inner loop of reviews, round after round until no real finding is left, then an outer loop, the final gate, which runs the slow jobs once on the settled head. No reviewer works during the final gate. This page is the model. The [after-code-change](after-code-change.md) workflow, its [Codex skill](../../.agents/skills/after-code-change/SKILL.md), the merge gate (`tools/pr-gate.py`) and the CI workflows implement it as written here. A release pull request into `main` is outside it: it runs everything on every push ([GitHub releases](development/releases.md#github-releases)).

```mermaid
flowchart TD
    open([Pull request opened or pushed]) --> inner
    subgraph inner [Inner loop: review, any number of rounds]
        reviewers["Greptile reads the head, Claude and Codex the opening one;<br/>CI runs the fast jobs and the host tests of what changed"] --> wait["Wait until every check and reviewer<br/>has reported on this head"]
        wait --> open_findings{"Real finding or<br/>red check open?"}
        open_findings -- yes --> fix["Fix all of them,<br/>push once"]
        fix --> reviewers
    end
    open_findings -- "no: gate says final_due" --> walk["E2e on what the review fixes touched, if they changed code<br/>(Android's in the cloud), docs"]
    walk --> outer
    subgraph outer [Outer loop: final gate, on one head]
        label["pr-gate.py --final labels it ready-to-merge"] --> full["The slow jobs run in full on this exact head,<br/>path-filtered"]
        full --> result{"Result"}
        result -- "a slow job failed, first attempt" --> rerun["The gate reruns that job once"]
        rerun --> result
    end
    result -- all green --> merge([Merge, pinned to that head])
    result -- "failed again,<br/>or a fast check failed" --> realfix["Fix it, push once:<br/>the push takes the label off"]
    realfix --> inner
```

## Contents

- [Why](#why)
- [The inner loop: review](#the-inner-loop-review)
- [The outer loop: final gate](#the-outer-loop-final-gate)
- [Which jobs run when](#which-jobs-run-when)
- [Who decides each step](#who-decides-each-step)

## Why

- **Pushes cancelled whole CI runs.** Pull request #1352 took 54 minutes from open to merge. A fix was pushed 21 minutes into the runs, then a docs commit a minute later, and each push cancelled the runs in progress (every workflow's `concurrency`): three runs of about 21 minutes thrown away.
- **The slow jobs set every round's pace.** On #1352: `Android e2e` about 31 minutes, `agent-upstream` about 29, the host's test suite about 24 on each OS, `Desktop e2e` about 18; everything else under 7 (`Prove`) or 3 ([today's times](#which-jobs-run-when)). Run on every push, they made each round of review fixes cost half an hour of waiting.
- **Most changes pass the final gate.** Before its pull request, a change is walked end to end, on this computer and, for Android and the host's Rust, [in the cloud](test-stack/in-the-cloud.md#in-a-change) ([after-code-change](after-code-change.md), step 1). Of 222 that reached the gate from 2026-12-21 to 12-28, 34 really failed ([results](merging-many-prs/results.md#what-each-stage-catches)): each costs one more pass of the outer loop.
- **Releases still run everything.** A release pull request into `main`, every push to a `release/*` branch, the nightly and manual runs keep every job on every run, as before: what the final gate defers on `dev`, the release checks again.

## The inner loop: review

Any number of rounds, no cap. Each round:

1. **The reviewers read the head**: Greptile each one, Claude and Codex the one the pull request opened with ([the reviewers](after-code-change/reviewers.md#the-reviewers); [why Claude reads it once](#claude-reviews-once-when-the-pull-request-opens)), and CI runs the fast jobs and the host tests of what the change touched ([which jobs run when](#which-jobs-run-when)).
2. **Wait until all of them are in** on this head: `python3 tools/pr-gate.py <n> --watch --approve-ci <sha>` settles only then. One call waits 4 minutes at most, shorter than a step's prompt cache lives, and is run again as its line says ([waiting for CI](clean-code/waiting.md#waiting-for-ci)); a build or test run here is waited for the same way, with `tools/run-long.py`.
3. **Fix every real finding and red check together, then push once** ([one push a round](#one-push-a-round)), each finding answered in its thread. The push runs the host tests of what changed in CI; only [what macOS alone runs](#macos-own-rust-tests-before-a-push) is tested before it, on a Mac.

It ends when no reviewer has an open real finding and every fast check is green: the gate then exits 6, `final_due`. It stops unmerged only on a finding that needs the user, a real one the writer can't fix, or rounds that change nothing on the same commit.

### One push a round

Every push to a pull request cancels its CI runs still in progress and starts Greptile again, so a fix pushed before every check is in throws those runs away. The rule is a script, not only this sentence: the `pre-push` hook (`.githooks/pre-push`, `tools/push-guard.py`) refuses a push to a pull request's branch while a check or reviewer is still at work on its head (`pr-gate.py`'s `busy()`: CI pending or running, Greptile hasn't scored the head, Codex hasn't reported, a final run under way), naming what it waits on. A head whose checks failed and that the gate settled without Greptile, silent for over 30 minutes, takes its fix's push, and so does a pull request with a `base_problem` (a [part of a chain](after-code-change/splitting.md#a-chain-of-pull-requests)). A branch with no open pull request, a push to another repository and a push the gate can't be read for (no `gh`, offline) pass. A push that can't wait (a conflict with `dev`, or a fix of what a Mac's walk found while the slow jobs run) goes with `CODYNC_PUSH_UNSETTLED='<why>' git push`, which prints the reason.

### macOS' own Rust tests before a push

No pull request into `dev` gets a macOS machine in CI, so nothing tests the Rust that only macOS runs, but a Mac. There the `pre-push` hook (`tools/push-guard.py`) refuses a push while the branch changes such code and its tests haven't passed on that Mac. It names the files, three at most, and the command, run with everything committed: `python3 tools/run-long.py --limit 3000 -- 'python3 tools/host-tests.py'`.

- **What counts** is a function, test module or other top-level item that names macOS (`target_os = "macos"`, or code neither Linux nor Windows builds), a file named or marked for it, a profile of its sandbox (`.sbpl`), and a manifest's table for it. `tools/host-tests.py` finds it in the diff (`macos()`), and runs the tests of the crates and modules it is in.
- **A module only macOS builds has `macos` in its name**: the line that marks it (`#[cfg(target_os = "macos")] mod keys;`) is in another file, where a change of the module doesn't show. `tools/host-tests-test.py` fails on one without.
- **On Linux and Windows the hook asks for nothing**: there the merge gate waits until [a Mac has walked such code](test-stack/who-tests-what.md#a-mac-walks-what-only-it-builds).
- **A pass counts until that code changes again**, so neither another commit nor `dev` merged in asks for a new one. It is recorded in the git folder, unless `HEAD` moved or a file under `host/` changed while the tests ran: then it isn't sure what they tested, and the script says what changed and how to run them again. Leave the worktree alone until they are done.
- **A push that can't run them** (a host that doesn't build on this Mac) goes with `CODYNC_PUSH_UNTESTED='<why>' git push`, which prints the reason.

**Decision (2026-12-30, the maintainer): no other Rust test runs on a computer before a push.** CI runs them on the push itself, whatever computer it comes from ([what runs, and when](test-stack/host-tests.md#what-runs-and-when)). It replaces the rule that every push which changed `host/` waited for its tests here, and its exception for a turn that took over 30 minutes to come (2026-12-22). In the 41 hours measured before it, Rust was 48% of the work that waited for its turn on this Mac, and of the 93 runs before a push that finished, 2 found a failing test. Code only macOS runs is rare: 13 of the 227 host changes merged in ten days touch any.

## The outer loop: final gate

Once the inner loop is done, on that one head:

1. **Local e2e on the changed parts**: the walk again, when the review fixes changed code since the first walk, and the docs step ([after-code-change](after-code-change.md), step 4). A commit from either is pushed, and that push is a new head: back to the inner loop, which settles at once when nothing in it is new.
2. **The full CI**: `pr-gate.py <n> --watch --approve-ci <sha> --final` labels the pull request `ready-to-merge` and waits. When a change made on Linux or Windows has code only a Mac builds, it exits 7 (`needs_mac`) right after the label: [a Mac walks that code](test-stack/who-tests-what.md#a-mac-walks-what-only-it-builds) while the slow jobs run. Run again, the gate waits for those jobs, then exits 7 until the walk is recorded too. The label's `labeled` event runs the slow jobs on this exact head, each still only when the pull request touches the paths in its own `paths:` filter. No cloud reviewer runs beside them.
3. **All green: merge**, pinned to that head (`gh pr merge --match-head-commit <sha>`).
4. **A slow job failed: flaky or real?** The gate tells them apart by itself: when only the final run's slow jobs failed, each on its first attempt, it reruns those runs' failed jobs once (`rerun-failed-jobs`) and waits. A pass is a flaky failure: the gate passes and the pull request merges without going back to review; the failed attempt is listed in the gate's `flaky`, for the report. A second failure, or any failure of a fast check, is real.
5. **A real failure**: fix it and push once. The push takes the label off and defers the slow jobs on the new head, so the pull request is back in the inner loop: Greptile looks at the fix, the fast jobs run, and once it settles, the outer loop runs again on the new head, the walk again included when the fix changed code.

**Old heads never count.** The final run's status and checks belong to the commit they ran on: the gate reads only the pull request's head, every push of such a pull request removes the label (`final-run.yml`), and the merge is pinned to the head the gate passed. A final run that passed on an older head says nothing about the new one. Only [a Mac's walk](test-stack/who-tests-what.md#a-mac-walks-what-only-it-builds) of an older commit still counts, until the code it walked changes. A final-run status that went green proves nothing by itself either: for each workflow it names, the gate also needs a job of the run the status links to (the final run itself, not the push run's `lint` or `changed`) to have succeeded, else it fails the run as `final run: <workflow> (no slow job ran)` (`skipped_final()`).

## Which jobs run when

On a pull request into `dev`, each only when the pull request touches its paths. The times are medians of our own, 2026-12-29 to 31, for the host tests of the first 12 to 20 runs in their new shape:

| Job | Each round of the inner loop | The final gate | About |
|---|---|---|---|
| `Repository lint`, `iOS lint`, `Tool tests`, `Security scan`, `PR validation` | yes | from the round before (no new run) | up to 4 min |
| `Release desktop` (desktop typecheck, lint, unit tests, interface catalogs; the installers when what they are made from changed) | yes | from the round before | 1 min; Windows' installers 21 and 23 |
| `UI screenshots` (the desktop's and Android's main screens before and after; a difference fails nothing: [how](ui-screenshots.md). A [text that doesn't fit](ui-screenshots.md#text-that-fits) on one does, in jobs of their own) | yes | from the round before | desktop 4 min, Android 19; the texts 4 and 22 |
| `Android` (build, unit tests), `codync-cloud` | yes | from the round before | 8 and 5 min |
| `codync-host / lint` and `lint for Windows` (formatting, clippy) | yes | from the round before | 3 and 4 min |
| `codync-host / changed` ([the host tests of what the change touched](test-stack/host-tests.md#what-runs-and-when)) | yes | from the round before | 7 min, 15 when it is the whole suite |
| `Prove` (a `fix:` pull request) | yes | from the round before | 9 min |
| Greptile | yes | from the round before | minutes |
| Codex | the opening one only | from the opening | minutes |
| `Claude review` | [the opening one only](#claude-reviews-once-when-the-pull-request-opens) | from the opening | minutes |
| `codync-host / test` (the whole suite on Linux and Windows, [four machines each](test-stack/host-tests.md#what-runs-and-when)) | deferred | yes | Linux 15 min, Windows 19 |
| `Desktop e2e` (Linux; Windows when it touches Windows) | deferred | yes | 26 min |
| `Android e2e` (the instrumented suite and every Maestro flow) | deferred | yes | 26 min |
| `agent-upstream` (every agent) | deferred | yes | 55 min |

A deferred workflow runs one short job, `final / decide` (`.github/workflows/final-run.yml`), which leaves a pending commit status `final run: <workflow>` on the head; the gate lists it as `deferred` and never passes while one is pending. A pull request that starts no slow job has no final run. A [part of a chain](after-code-change/splitting.md#a-chain-of-pull-requests) that still opens into the part before it defers its slow jobs the same way, and gets its final run once it points at `dev`. A fork's pull request (its token can't post the status) runs the slow jobs on every push, the host's whole suite in place of `changed`. A Dependabot one defers them as ours do: [its token can](dependency-updates.md#security).

### Claude reviews once, when the pull request opens

**Decision (2026-12-25, the maintainer): Claude reviews a pull request once, when it opens, as Codex does: no later push, and nothing at the final gate.** There is no exception while Greptile is out of credits. It replaces the decision of 2026-12-24 (at the opening and once more at the final gate).

**Why.** From 12-17 to 12-24 Claude posted 696 reviews on 266 pull requests. The 266 opening ones gave 39 findings that were then fixed (25 P1, 13 P2, 1 pre-existing); the 430 later ones, which posted P1s only, gave 10. That is about 2% of the later reviews. So the final gate runs the slow jobs and nothing else, and no finding can arrive while they run.

| Event | What happens |
|---|---|
| Opened, or a draft marked ready | Claude reviews the whole diff |
| Opened as a light change | No review. If a later push makes it more than light, that push gets the one review, of the whole diff |
| A push, reopened, marked ready again, after its review | Nothing: a job of a few seconds that finds the pull request reviewed |
| The review couldn't be made (no usable token, or its run failed) | The pull request gets the comment `Claude did not review …`, nothing is held, and [the local reviewer](after-code-change/reviewers.md#the-local-reviewer) reads the change. A push doesn't try again; running that run again, or closing and reopening the pull request, does |
| The answer couldn't be posted (it was empty or held something shaped like a credential, or GitHub refused the post) | Only the red `post` job says so, and it holds the merge: there is no comment, so the local reviewer isn't started. The next push tries the review again, and may repeat a thread that was already posted (they are matched per commit) |

One run per pull request at a time, so a push made while the review runs waits for it and then finds it posted.

**The trade-off.** Code pushed after the opening is read by Greptile, on each push, and by no other cloud reviewer. While Greptile is [out of credits](clean-code/pull-requests.md#when-greptile-is-out-of-credits), no cloud reviewer reads it at all: only [the local reviewer](after-code-change/reviewers.md#the-local-reviewer) does, once, and only when the pull request touches a sensitive path, a bot opened it or Claude's review couldn't be made. What is pushed after that read merges on the tests alone. The cost is known: 4 of the 10 findings above, all P1, came after Greptile ran out on 12-20.

## Who decides each step

Each step is decided by a script or a CI job reading the head's state, never by an agent's judgment:

| Step | Decided by |
|---|---|
| A push waits until every check and reviewer is in | `tools/push-guard.py` (the `pre-push` hook), from `pr-gate.py`'s `busy()` on the pull request's head |
| A Mac's push that changes Rust only macOS runs had that code's tests pass there | `tools/host-tests.py` (finds the code in the diff, records the commit that passed), checked by `tools/push-guard.py`; `CODYNC_PUSH_UNTESTED` lets one through that can't run them |
| The inner loop is done | `tools/pr-gate.py` (`decide()`, exit 6 `final_due`): every fast check passed on the head, Greptile scored that head at its `min_score` or higher (or is [out of credits](clean-code/pull-requests.md#when-greptile-is-out-of-credits) where the gate allows that), Codex reported, it opens into `dev` and did when its checks started (`base_problem`), every reviewer's finding answered and its thread resolved, `Prove`, `iOS lint` and the host's two lints passed where the title or files ask for them, no conflict, a valid title |
| Which host tests a push runs, and on how many machines | `tools/host-tests.py --since`, asked by each of `host.yml`'s four `changed` jobs: the first runs all of what the change picks, or the four share the whole suite, and one with nothing to run ends within seconds |
| A Mac still has to walk the change | `tools/pr-gate.py` with `tools/mac-walk.py`: on any computer but a Mac, from the diff and the commit status `walk on a Mac`; on a Mac, only once that status is there |
| The label `ready-to-merge` goes on | `tools/pr-gate.py --final`, only on that `final_due` verdict. The after-code-change workflow passes `--final` once its loop has walked again and written the docs; the Codex skill runs it on exit 6 |
| The slow jobs run now or wait | `.github/workflows/final-run.yml`: the label's `labeled` event runs them; any other event of a pull request from this repository's branches that doesn't open into `main` defers them |
| Claude reviews the pull request or not | `.github/workflows/claude-review.yml`: its *See whether this pull request had its review* step, from what it said there before, then the [tier](after-code-change/tiers-and-tests.md#tiers) |
| The label comes off | `.github/workflows/final-run.yml`, on every push (and opened, reopened) of the pull request |
| A failed slow job is flaky or real | `tools/pr-gate.py` (`rerun_final()`): one rerun of the final run's failed jobs, on their first attempt only |
| The slow jobs really ran and passed | `tools/pr-gate.py` (`skipped_final()`): each green final-run status needs a job of the run it links to that succeeded |
| The merge | `tools/pr-gate.py` exit 0 on the head (its checks and statuses are that commit's; only a Mac's walk may be an older one's), then `gh pr merge --match-head-commit <sha>` |

The gate is `tools/pr-gate.py`: the repository's ruleset requires no status check (it blocks force pushes and deleting `dev` and `main`), so nothing on GitHub's side waits on a check that a deferred workflow never reports.

**An older copy of the gate** (a worktree from before this model) reads the pending `final run:` status, or `walk on a Mac`, as a check still running and waits until it times out, never passing without the slow jobs: merging `origin/dev` into the branch brings the new gate.
