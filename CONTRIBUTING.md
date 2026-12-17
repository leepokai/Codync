# Contributing to Codync

Thanks for helping! **We'd rather get an issue than a pull request.** Bugs and ideas both go in an
[issue](https://github.com/leepokai/Codync/issues/new/choose); security holes go to a
[private advisory](https://github.com/leepokai/Codync/security/advisories/new), never a public issue.

## Issues first

- **A bug**: your Codync version, your devices and their systems, the agent and its version, the exact steps to
  reproduce it, and the error text or logs if you have them (remove tokens and anything private first).
- **An idea**: the problem you want solved, and what you'd like Codync to do about it. One idea per issue.

The [issue templates](.github/ISSUE_TEMPLATE/) ask for all of this.

Why an issue: one change often has to reach the iPhone, Android, desktop and terminal apps and the docs together,
and be tested end to end on a real host. A pull request from outside also goes through a security check and runs in
an isolated VM first. So starting from a clear issue is usually faster than starting from code.

## Pull requests

Pull requests are still welcome, small bug fixes above all. For a feature or a large change, please open an issue
and agree on the approach there before you write the code.

- Open them against `dev`, never `main`.
- Give them a [Conventional Commit](https://www.conventionalcommits.org/) title, such as `fix(host): keep the queue`,
  and fill in the template's *Validation* section: CI checks both.
- Read [AGENTS.md](AGENTS.md) for how the code is laid out and what a change has to include (tests, every client a UI
  change reaches, docs).

Every pull request gets a security check, and its code is built and run only in an isolated VM until the maintainer
has read it ([how we review](docs/guides/issue-pr-review.md)).

## Build and dependency changes

A pull request from outside the project can't change what runs while Codync is installed or built, its
dependencies, CI, git hooks, or the instructions for AI agents and reviewers. That covers lockfiles, `Cargo.toml`,
`Package.swift`, Gradle files, `build.rs`, build and tool configs, shell scripts, `tools/`, `packaging/`,
`.github/`, `.githooks/`, `AGENTS.md` and `.claude/`, among others; in a `package.json`, everything but the scripts
npm runs only when asked (so `postinstall`, `prepare`, `pre…`/`post…` and the dependency fields count). A version
bump is one of these too: leave the version to the maintainer. The full list is in the
[security check](docs/guides/security-check.md#build-and-dependency-changes-from-outside).

Changes like these are the easiest to hide and run the moment a branch is built, so CI's *PR validation* check fails
a pull request that has one and names the files. If you need one (a new dependency, a build setting, a CI fix), take
it out of your pull request and [open an issue](https://github.com/leepokai/Codync/issues/new/choose) saying what
you need and why; the maintainer will make that change, and your pull request can then build on it.
