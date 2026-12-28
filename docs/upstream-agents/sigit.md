---
description: Read when a bot on siGit Code misbehaves, or before you change or drop what Codync works around in it.
---

# siGit Code

What Codync works around in siGit Code (`sigit`, the ACP registry's binary build). Rows follow
[upstream agent bugs](README.md).

| Behavior | Codync's workaround | Upstream | Remove when |
| --- | --- | --- | --- |
| A session it opens only to list its models takes 3 to 11 GB of memory within a minute (1.7.12 on a Linux x86_64 runner, 2026-12-15: its ACP process, started in an empty folder, with no prompt sent; likely its on-device model loading) and doesn't answer before the host's one-minute model-discovery limit; on a 16 GB machine a few of these in a row used all its memory | Not patched for an installed siGit. Reading an agent's models no longer downloads and starts a registry agent that isn't installed yet (`NotDownloaded` in `host/src/agent/auth/agent.rs`), so it runs only once a bot has started on it | none opened: not yet known whether it is a defect or its local inference by design | Model discovery for siGit answers within the limit without loading a local model |
