---
description: Read before migrating workflow graph execution or script conversion out of the host.
status: built
updated: 2027-01-01
---

# Standalone workflow core

**Now:** [Rust crate boundaries](../architecture/rust-crates.md) describes the portable engine and the host’s responsibilities.

## Goal

Run the same graph decisions in the host and in an offline test with a fake executor, including a branch, an approval wait, resume and failure. Parse a script and round-trip a canvas without a database, agent login or running host.

## Decided

- 2027-01-01: Keep the libraries unpublished in the host workspace. Why: Share trigger values and calendar arithmetic with routines so wire formats and cron validation cannot drift. The host still owns the scheduler.
- 2027-01-01: Move existing files intact where possible. Why: Each part switches production callers and tests in the same PR. Count changed lines with the repository planner before shipping each part.
- 2027-01-01: Keep authorization, retries with effects, SQLite, agent selection and fallback, child isolation, wakeups and delivery in the host. Why: Decisions in the library are data, never permission.

## Parts

| Part | State | Pull request |
|---|---|---|
| Model, validation, outlines, graph traversal and transitions, shared trigger values, standalone executor tests | built | #1984 |
| Portable script requests, parsing, canvas conversion and round-trip tests | built | #1985 |
| Script engine decisions and host parity tests with isolation retained in the host | built | not recorded |

## Open decisions

None.

## Not doing

- Publishing packages, creating another repository, changing the wire, storage or script languages, or migrating unrelated features.
