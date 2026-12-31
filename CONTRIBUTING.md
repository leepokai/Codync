# Contributing to Codync

Thanks for helping! **We'd rather get an issue than a pull request.** Bugs and ideas both go in an
[issue](https://github.com/leepokai/Codync/issues/new/choose); security holes go to a
[private advisory](https://github.com/leepokai/Codync/security/advisories/new), never a public issue.

## Issues first

- **A bug**: your Codync version, your devices and their systems, the agent and its version, the exact steps to
  reproduce it, and the error text or logs if you have them (remove tokens and anything private first).
- **An idea**: the problem you want solved, and what you'd like Codync to do about it. One idea per issue.
- **Your suggested approach**, if you have one: which part of the code you would change and how, and what else you
  considered. You can link a branch or diff in your own fork as a reference.

The [issue templates](.github/ISSUE_TEMPLATE/) have a field for each of these.

## Credit for your ideas

**When we use your idea of how to fix or build something, we name you as a co-author**, whether it came from an issue
or a pull request. You don't have to write any code.

- Our commits that use it carry your name (`Co-authored-by`).
- Our pull request links back to your issue or pull request and thanks you there.
- The first time, unless you already had a pull request merged, ours also gets a comment with the link that adds you to
  the [Codync Discord](https://discord.codync.dev) with the **Contributor** role.

An issue that only reports a problem, or whose suggested approach we don't use, doesn't make you a co-author. We still
reply, and we're thankful for it all the same.

## Pull requests

Pull requests are open, but please know this before you write one: **we will very likely close a pull request from
outside, small bug fixes included, learn from how it does things, and write our own version.** That says nothing bad
about your work. There are two reasons:

- **Security**: Codync runs agents and commands on people's own computers, so all code from outside, whoever wrote it,
  needs a full check before it can be merged.
- **Quality**: every change has to be tested in each app it touches and on a real host, and we can vouch for that best
  with code we wrote and tested ourselves.

When our version uses your approach, [you get the credit](#credit-for-your-ideas).

If you open one:

- Open it against `dev`, never `main`.
- Give it a [Conventional Commit](https://www.conventionalcommits.org/) title, such as `fix(host): keep the queue`,
  and fill in the template's *Validation* section: CI checks both.
- Android is built and tested by CI, on your pull request too, so Gradle and the emulator refuse to start here without
  a reason. To run them on your own computer, put `CODYNC_ANDROID_HERE='a fork'` before the command.
- Read [AGENTS.md](AGENTS.md) for how the code is laid out and what a change has to include (tests, every client a UI
  change reaches, docs).

Every pull request and issue gets a security check first, then we read it and decide whether to build our own version
([how we review](docs/guides/issue-pr-review.md)).

## Cloud computer providers

Do you run a cloud computer or sandbox service and want it in Codync Cloud? When you open the issue or pull request,
please also email [kevin@codync.dev](mailto:kevin@codync.dev) to see whether you can provide a test API key or credits,
so we can test creating, sleeping, waking and deleting a computer on your service end to end. Send a key only by email,
never in an issue, a pull request or a comment: those are public. A test key helps us try your service; it doesn't mean
we will add it.

## Codync Dev accounts

Signing in to a development build (Codync Dev) makes an account in our development environment, which is only for
testing and holds few accounts. **A Codync Dev account nobody has used for 30 days is deleted automatically**, without a
notice. Signing in, using a Codync Dev app, and a computer connected to the development cloud all count as use.

With the account go its email address, its signed-in devices and their access to your computers, the computers
listed in it, its cloud assistants, and the provider keys saved for Codync Cloud: a cloud computer is stopped but
stays in your provider account, and the secrets stored on it can't be opened again. Bots and chats on your own
computer stay there.

To come back, sign in again: you get a new, empty account. Accounts of the released Codync app are separate and never
touched by this.

## Build and dependency changes

A pull request from outside the project can't change what runs while Codync is installed or built, its
dependencies, CI, git hooks, or the instructions for AI agents and reviewers. That covers lockfiles, `Cargo.toml`,
`Package.swift`, Gradle files, `build.rs`, build and tool configs, shell scripts, `tools/`, `packaging/`,
`.github/`, `.githooks/`, `AGENTS.md` and `.claude/`, among others; in a `package.json`, everything but the scripts
npm runs only when asked (so `postinstall`, `prepare`, `pre…`/`post…` and the dependency fields count). A version
bump is one of these too: leave the version to the maintainer. The full list is in the
[security check](docs/guides/security-check/outside-code.md#build-and-dependency-changes-from-outside).

Changes like these are the easiest to hide and run the moment a branch is built, so CI's *PR validation* check fails
a pull request that has one and names the files. If you need one (a new dependency, a build setting, a CI fix), take
it out of your pull request and [open an issue](https://github.com/leepokai/Codync/issues/new/choose) saying what
you need and why; the maintainer will make that change.
