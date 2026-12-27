---
description: Read when a bot on Minion Code misbehaves, or before you change or drop what Codync works around in it.
---

# Minion Code

Rules: [README](README.md).

| Defect | Codync's patch | Upstream | Drop when |
|---|---|---|---|
| Version 0.1.44 exits before answering ACP `initialize` both from its installed command and through `uvx` on [Linux](https://github.com/leepokai/Codync/actions/runs/50621947714) and [Windows](https://github.com/leepokai/Codync/actions/runs/50645194600). The cause is unknown. | No runtime workaround. The comparison in `registry/real.rs` checks installation and reuse, and requires a reply whenever the old command answers. | [#762](https://github.com/leepokai/Codync/issues/762) tracks the install change. | Both commands answer consistently in CI. |
