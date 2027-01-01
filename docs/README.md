---
description: Read first when you look for a page in docs/ and don't know which one.
---
# Codync documentation

## Progressive disclosure

**Progressive disclosure is the first design priority for Codync documentation and agent context.** Show what the reader needs to take the next step safely. Keep applicable instructions, safety limits and uncertain outcomes in view. For background, link directly to the original section or record the reader is allowed to access and say when to open it.

See [writing docs](guides/writing-docs.md#the-shape) to organize a page and [agent handoffs](architecture/overview.md#agent-handoffs) to decide what a receiving session needs.

## Find a page

These pages describe the code you have checked out. A documented feature is not a claim that its deployed service was verified: a source review, a build, local tests and production are different checks.

Every page opens with a `description` that says when to read it, so list them before you open one:

```sh
git grep -h -A1 '^---$' -- docs/guides | grep '^description'   # one area
git grep '^description:' -- docs | grep -i windows             # one word, with the file names
```

A subject too big for one page is an overview (`guides/test-stack.md`) that links its detail pages, in the folder of its name (`guides/test-stack/`). Open the overview, then the page it names. The pages in [tools/docs-long-pages.txt](../tools/docs-long-pages.txt) are older than this and longer, most without a description: the index of their area says what they hold.

| Area | What it holds |
|---|---|
| [Guides](guides/README.md) | How to build, test, review, release, deploy and write here |
| [Architecture](architecture/README.md) | Boundaries, data flow, processes, permissions, where a file belongs |
| [Features](features/README.md) | What each feature does now and where its code is |
| [Design](design/README.md) | UI rules, and the design of larger features |
| [Reference](reference/README.md) | Wire protocol, compatibility, analytics events, secrets |
| [Plans](plans/README.md) | What is proposed, approved or being built, with its decisions |
| [Upstream agents](upstream-agents/README.md) | Bugs of the coding agents, one page each |
| [Investigations](investigations/README.md) | Production errors traced to their cause, dated |
| [Reviews](reviews/README.md), [archive](archive/README.md) | Frozen evidence, and the plans that were built or dropped, never current instructions |

[Roadmap](roadmap.md): where the product is heading.

## The ones most tasks need

| When you | Read |
|---|---|
| Brief another agent, answer its design question or propose a design | The pages of that area; name them in the brief as its source of truth |
| Make, review, test and land a code change | [After code change](guides/after-code-change.md), [test stack](guides/test-stack.md) |
| Ask how one maintainer merges up to 70 pull requests a day | [Merging many pull requests](guides/merging-many-prs.md) |
| Look for a module, or for where a file belongs | [File structure](architecture/file-structure.md) |
| Want to know how host, clients and cloud fit | [Architecture](architecture/overview.md) |
| Change a screen or a button | [UI conventions](design/ui-conventions.md) |
| Add or change a page here | [Writing docs](guides/writing-docs.md) |

Outside this folder: the rules in [AGENTS.md](../AGENTS.md) and in the `AGENTS.md` of `host/`, `apps/`, `cloud/` and `web/`, and the services' own [cloud/README.md](../cloud/README.md) and [relay/README.md](../relay/README.md).
