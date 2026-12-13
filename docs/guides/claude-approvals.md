# Claude Approvals

Claude Approvals is Anthropic's GitHub check ("Claude Approvals", from the Claude GitHub App). Its policy is
[`.claude/approvals.yml`](../../.claude/approvals.yml): rules give each changed file a verdict (what Claude may do, how
many people must approve). It adds to the merge gate in [into dev](clean-code.md#into-dev-through-a-pull-request)
(`tools/pr-gate.py`: CI, Greptile 4/5 or 5/5 on sensitive paths, every thread handled) and never replaces it.
Official docs: [setup](https://code.claude.com/docs/en/approvals-setup) and
[policy](https://code.claude.com/docs/en/approvals-policy).

## What the policy says

Only one person has write access, so a rule asking for "two people" or "someone other than the author" could never be
met. The policy therefore asks for Claude's review, not for more people:

- **Every path**: the author's own say (`seats: 1`); Claude never approves (`claude: comments`). That also stops
  Claude's approval counting as a required GitHub approval.
- **Sensitive paths** (the gate's `SENSITIVE` list, plus `packaging/`, `AGENTS.md`, `CODEOWNERS`, `.mcp.json`, and all of
  `.github/` and every `.claude/` folder, the policy file and classifiers included): `claude: blocks` until Claude's
  Code Review passes. A failed review blocks; a review that errored or never finished falls back to the author, so
  an outage cannot lock the repository (Greptile 5/5 still holds the merge then). Claude never approves these.
  Policy files and `.claude/classifiers/` always take a person whatever a rule says, and no bot counts.
- The path list is `SENSITIVE` in `tools/pr-gate.py`, copied. `python3 tools/claude-approvals-test.py` (run by Tool
  tests) fails when a gate path is missing from the policy. Add new sensitive paths to both.

A finding of Code Review has no list of who may resolve it, so nobody can dismiss one by resolving its thread: fix it
and push, or comment `@claude review` for a new review. That keeps a "high" finding from being closed by its author.

## Why not two reviewers

The docs' starter asks for two people. With one writer that locks every change under `.claude/` forever, and the check
can never go green after a failed review. If a second person (or a machine user, which counts as a person) gets write
access, raise the sensitive rule to `seats: [{ count: 1, from: [humans, "!pr/authors"] }]`, after checking that
at least two people besides the author can fill it.

## Editing the policy

Claude Approvals reads the policy from the default branch, `main`, so a change reaches `main` with the next release
(pull requests into `dev` meet the check only once `main` has the enforcing file and the check is required on `dev`).
`.claude/` is a sensitive path, so every policy change takes Greptile 5/5 and Claude's review. A change that asks for
less on a sensitive path, drops the `"**"` rule or removes an override's `if` is a weaker gate: say so in the pull
request. Every changed file must stay matched by a rule with a verdict, or a pull request of
those files merges unreviewed.

## Going live (the maintainer's steps on GitHub)

The policy starts in `mode: observe`: the check reports "(observe mode)" and gates nothing. In order:

1. Claude organization on a Team or Enterprise plan (not Zero Data Retention, HIPAA or CMEK), with usage credits and
   spend limits set under Organization settings → Usage (Code Review and classifier rows). Observe mode is billed.
2. Install the Claude GitHub App on `leepokai/Codync` and link it to the Claude organization.
3. Merge the pull request that adds the policy (Claude comments that it found the policy file valid); open a
   non-draft pull request and look for the "Claude Approvals" check titled "(observe mode)".
4. Delete the `mode: observe` line in a pull request (it is sensitive: Code Review and Greptile 5/5), merge it, wait five
   minutes, then comment `@claude approvals rerun` on each open pull request.
5. In the branch rules for `dev` and `main`, require the status check "Claude Approvals" **from the Claude app**, not
   "any source" (any workflow can post a check of that name). `tools/pr-gate.py` already counts every non-Greptile
   check, so the gate follows without a change.
6. Turn on "Dismiss stale pull request approvals when new commits are pushed" if GitHub requires approvals; leave the
   required approval count alone (a solo repository needs none).
