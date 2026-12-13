#!/usr/bin/env python3
"""Self-check: every SENSITIVE path of tools/pr-gate.py is also under the sensitive rule of .claude/approvals.yml.

python3 tools/claude-approvals-test.py

The merge gate asks Greptile for 5/5 on SENSITIVE paths; the approvals policy must block the same paths until Claude's
review passes, so a path added to one list and not the other fails here. Reads the policy's quoted `paths` items by text
(no YAML library), so the file keeps one pattern per line.
"""

import importlib.util
import pathlib
import re
import sys

sys.dont_write_bytecode = True
tools = pathlib.Path(__file__).parent
spec = importlib.util.spec_from_file_location("gate", tools / "pr-gate.py")
gate = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gate)

policy = (tools.parent / ".claude" / "approvals.yml").read_text()
assert re.search(r"^version: 1$", policy, re.M), "approvals.yml must say version: 1"
sensitive_rule = policy.split("claude: blocks")[0].split("purpose: \"Sensitive paths")[1]
globs = re.findall(r'^\s+- "([^"]+)"$', sensitive_rule, re.M)
assert globs, "no sensitive paths found in the policy"


def regex(glob):
    """`**/` is any folders (or none), `**` anything, `*` anything but `/`."""
    out, i = "", 0
    while i < len(glob):
        if glob.startswith("**/", i):
            out, i = out + "(?:.*/)?", i + 3
        elif glob.startswith("**", i):
            out, i = out + ".*", i + 2
        elif glob[i] == "*":
            out, i = out + "[^/]*", i + 1
        else:
            out, i = out + re.escape(glob[i]), i + 1
    return re.compile(out + "$")


rules = [regex(g) for g in globs]
missing = []
for pattern in gate.SENSITIVE:
    # A path the gate's fnmatch pattern matches: `*` becomes a word, a trailing `*` and `/*` a file in that folder.
    sample = pattern.replace("/*", "/x.txt") if pattern.endswith("/*") else pattern
    sample = sample.replace("*", "x")
    if not any(r.match(sample) for r in rules):
        missing.append(f"{pattern} (e.g. {sample})")
assert not missing, "SENSITIVE paths missing from .claude/approvals.yml's sensitive rule:\n  " + "\n  ".join(missing)
assert regex("**/*crypto*").match("host/src/crypto.rs") and not regex("cloud/**").match("docs/cloud/x")
print("ok")
