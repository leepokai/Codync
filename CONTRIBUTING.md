# Contributing to Codync

Thanks for helping! Bugs and ideas go in an [issue](https://github.com/leepokai/Codync/issues/new/choose); security
holes go to a [private advisory](https://github.com/leepokai/Codync/security/advisories/new), never a public issue.

## Pull requests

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
