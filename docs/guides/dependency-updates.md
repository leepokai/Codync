# Dependency updates

Every dependency stays on its latest stable release, majors included. [Dependabot](https://docs.github.com/en/code-security/dependabot)
opens the pull requests every week (`.github/dependabot.yml`), and a bot of ours finishes each one like
[a change of our own](after-code-change.md) and merges it into `dev`.

## What Dependabot opens

| Ecosystem | Folders | Commit and title prefix |
|---|---|---|
| npm | `/apps/desktop`, `/web`, `/cloud`, `/relay`, `/private-relay`, `/discord`, `/tools/agent-upstream` | `build(deps)`, `build(deps-dev)` |
| bun | `/marketing/app-store-screenshots` | `build(deps)`, `build(deps-dev)` |
| cargo | `/host` (the whole workspace), `/apps/screen-linux` | `build(deps)` |
| gradle | `/apps/android` (`gradle/libs.versions.toml` and the build scripts) | `build(deps)` |
| swift | `/apps/ios/Kit` | `build(deps)` |
| github-actions | `/` (`.github/workflows/`) | `ci(deps)` |

- **When**: every Monday at 06:00 Asia/Taipei (Sunday 22:00 UTC). A routine that processes them runs a few hours later.
- **Into `dev`** (`target-branch: dev`), never `main`.
- **Grouped**: one pull request per folder for all its minor and patch updates (the `minor` group); each major update
  is a pull request of its own, so its migration has room. At most 5 open pull requests per folder.
- **Cooldown**: Dependabot offers a release only once it is 7 days old. A freshly published version is the one most
  likely to be a hijacked or broken release (a stolen maintainer token, a malicious version, one yanked hours later),
  and those are usually caught and pulled within days, before Dependabot would ever offer it to us. Seven days is
  also the least zizmor's `dependabot-cooldown` audit accepts. It applies to version updates only; a security fix
  can still be taken at once by hand.
- **Not covered**: the Swift packages pinned in `apps/project.yml` (Clerk, WebRTC; Dependabot can't read XcodeGen
  specs, so [a script of ours checks them](#swift-packages-in-appsprojectyml)), the Rust toolchain files, Node and Java versions in CI, and `host/vendor/`
  (a patched copy, not a dependency). `cloud/machines` and `apps/desktop/src` have no dependencies.
- **When it starts**: Dependabot reads `.github/dependabot.yml` only from the default branch, `main`, so a change to it
  takes effect with the next release. Its first run after that opens pull requests for every folder at once, not at
  the weekly time. The outside-files exception below waits for the same release: `pull_request_target` runs
  `pr-validation.yml` and `tools/pr-outside-files.py` from `main` too.

Security updates (Dependabot's alerts turned into pull requests) are a separate repository setting, off today; these
are version updates.

## Security

- **No secrets for Dependabot.** GitHub runs a Dependabot pull request's `pull_request` workflows with a read-only
  token and no Actions secrets, as for a fork. Nothing is added to the repository's Dependabot secrets, and no
  workflow is given extra permissions for it. Steps that need a secret skip themselves (the account e2e specs,
  [test stack](test-stack.md)); the Claude review skips bot pull requests, so the local reviewer reads them instead.
- **Nothing is approved or merged by itself.** No auto-approve of workflow runs, no GitHub auto-merge: every merge
  goes through the gate below.
- **The outside-files check** (`tools/pr-outside-files.py`) checks a Dependabot pull request only for files that
  steer agents and reviewers (`AGENTS.md`, `.claude/`, …), which Dependabot never touches: it is GitHub's own app
  (login `dependabot[bot]`, user type `Bot`), it opens branches in this repository only, and only people with write
  access can push onto them. Anyone else's pull request is still checked in full
  ([build and dependency changes from outside](security-check.md#build-and-dependency-changes-from-outside)).
- **Once we push to its branch, CI runs as ours**, with our secrets, and the walk runs its install scripts on this
  Mac. So the diff is read first (step 1 below).
- `gradle/actions/setup-gradle`: from v6 its default cache (Enhanced) is a proprietary component under Gradle's
  terms of use, and whether to accept it or use the MIT `cache-provider: basic` is the maintainer's decision, still
  open. Dependabot only changes the pinned sha and its version comment, never the `with:` inputs, so a bump that
  reaches v6 goes to the maintainer first (a terms change, step 2 below) and is not merged with the default cache.

## Processing a Dependabot pull request

Dependabot's pull requests are dependency changes we asked for, not an outside contributor's: they go through
**after-code-change**, as our own, never `review-issue-pr` (whose outside-PR path closes the pull request and
rebuilds it, or squash-merges it with no dependency file of ours allowed on the branch).
List them with `gh pr list --base dev --author app/dependabot`, oldest first, one at a time:

1. **Read the diff before anything runs.** Which packages moved, from what to what; in the lockfile, a new package,
   a resolved URL outside the usual registry, a new install script, or a package that changed owner. Read each
   bumped package's release notes for breaking changes, a license or terms change, a new cost, or a change users
   would notice. Anything suspicious stops here and goes to the maintainer.
2. **Ask the maintainer first** only when an upgrade changes a license or terms, adds a cost, or changes behavior
   users notice. Everything else, majors included, goes ahead.
3. **Work on its branch.** `git fetch origin <headRef> && git worktree add --track -b <headRef>
   .claude/worktrees/deps-<n> origin/<headRef>`, so the open pull request is reused and no new one opened.
4. **Make it work there.** A major bump's migration (API changes, config renames, new lint errors) is done in the same
   pull request, as is anything that must move with it: WebRTC is pinned in both `apps/ios/Kit/Package.swift` and
   `apps/project.yml` (then `xcodegen generate --spec apps/project.yml`; `tools/check-swift-pins.py` fails until they
   agree), the two `rust-toolchain.toml` files move together. Fix what the bump breaks; never pin an old version to dodge a migration.
5. **Version bump**: when the update reaches shipped code (`apps/`, `host/`, `packaging/`) and the version equals the
   latest `v*` tag, `tools/bump-version.py patch` (a crate's own version too, per AGENTS.md "Versioning & releases").
   Most weeks `dev` is already ahead and nothing is needed.
6. **Run after-code-change** from that worktree:
   `{"change": "<the bump, what moved and what the release notes say changed; the flows that use it>", "localReview": true}`,
   with `"atLeast": "standard"` when it reaches shipped code, so the walk runs on the affected client. It walks it,
   waits for CI, Greptile and Codex, settles their findings and merges with a merge commit once
   [the gate](clean-code.md#into-dev-through-a-pull-request) passes (5/5 when it touches `.github/` or another
   sensitive path). A title over 72 characters is retitled by the gate step (`gh pr edit --title`).
7. **Leave the rest to Dependabot.** After a merge it rebases its other open pull requests itself. One we pushed to it
   no longer touches: never comment `@dependabot recreate` or `rebase` on it (that drops our commits); merge
   `origin/dev` into it instead.

A pull request that can't be made to pass in two rounds stays open with a comment saying why, and is reported to the
maintainer. To skip a version for good, comment `@dependabot ignore this major version` (or `minor`/`dependency`) and
say why in the report.

## Swift packages in apps/project.yml

Dependabot can't read XcodeGen specs, so the remote packages pinned in `apps/project.yml` (Clerk for the iPhone app,
WebRTC for Codync Screen on the Mac) get no pull requests. `tools/check-swift-pins.py` covers them:

- **Agreement (fails)**: a package URL pinned in more than one place, `apps/project.yml` and every tracked
  `Package.swift` (WebRTC is in `apps/ios/Kit/Package.swift` too), must have the same requirement everywhere, and the
  tracked `Package.resolved` of `apps/Codync.xcodeproj` must exist and hold every package the project resolves
  (`apps/project.yml`'s and those of its local packages, `apps/ios/Kit`), at each exact pin's version. `.git`, case and
  a trailing slash in the URL don't count; a trailing `# comment` in `apps/project.yml` is ignored, and a block it
  can't read stops it with a message. It runs offline on the staged copies in the pre-commit hook when a commit
  changes `apps/project.yml`, a `Package.swift` or a `Package.resolved`, and in CI's *Repository lint* on every pull request and push to `dev`, so a
  Dependabot bump of `apps/ios/Kit` that leaves `apps/project.yml` behind fails until both move.
- **Newer releases (warns)**: for each remote package in `apps/project.yml`, the highest GitHub release that is no
  draft, no prerelease and no suffixed tag (`-beta`), compared as numbers (WebRTC's `159.0.0`), once it is 7 days old
  (the same cooldown as Dependabot's; a younger one is listed as a note with the day it's offered). A newer one is a
  warning annotation on the pin's line; a network error or GitHub's rate limit is a warning too, never a failure. CI
  passes the workflow's `GITHUB_TOKEN`; locally `GH_TOKEN=$(gh auth token)` raises the rate limit.

The weekly routine that processes Dependabot's pull requests also runs
`GH_TOKEN=$(gh auth token) python3 tools/check-swift-pins.py`, and for each warning upgrades that package itself, as
a change of our own from a worktree of `origin/dev`: the version in every place it is pinned,
`xcodegen generate --spec apps/project.yml`, the packages resolved again
(`xcodebuild -resolvePackageDependencies -project apps/Codync.xcodeproj`, which rewrites the tracked
`Package.resolved`), the release notes read as in steps 1 and 2 above, then steps 5 and 6.

## Peer ranges held open

- **`web/` on ESLint 10.** `eslint-config-next` bundles `eslint-plugin-react` 7.37, `eslint-plugin-import` 2.32 and
  `eslint-plugin-jsx-a11y` 6.10, whose `eslint` peer range stops at 9. `web/package.json`'s `overrides` point those
  three plugins' `eslint` at ours (`$eslint`), so `npm ci` resolves. Every rule the site's config turns on runs on 10;
  a few it leaves off (`react/jsx-equals-spacing`, `react/jsx-tag-spacing`, `react/jsx-curly-spacing`,
  `react/jsx-one-expression-per-line`, `import/order`) call APIs ESLint 10 removed and crash, so they stay off
  (`web/eslint.config.mjs`). When a bump brings versions of those plugins whose peer range includes ESLint 10, delete
  the overrides and that comment in the same pull request.
