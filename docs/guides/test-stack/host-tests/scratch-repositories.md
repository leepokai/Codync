---
description: Read before you write a test in tools/ that runs git, or when repo-lint's tool-test-git fails.
---
# Tests never touch the real repository

Tool tests (`tools/**/*-test.{mjs,py}`) build scratch repositories, and one started from inside a git hook inherits
the hook's environment. Git gives a hook `GIT_DIR`, `GIT_INDEX_FILE` and friends pointing at the
repository being committed, and those beat `git -C <scratch>`: a test that kept them once committed its scratch commits onto the real branch, set `core.bare` and wrote
`user.email t@t` into the shared `.git/config`, so the next commits there were authored `t <t@t>`. So a tool test
clears every `GIT_*` variable from its own environment first (or hands git one without them), and gives commits their
identity per command (`git -c user.name=t -c user.email=t@t commit`, or `GIT_AUTHOR_*` / `GIT_COMMITTER_*`), never
with `git config user.*`. `tools/repo-lint.mjs`'s `tool-test-git` rejects a git call that keeps the caller's variables
and an identity written into a config.
