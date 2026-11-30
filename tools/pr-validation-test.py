#!/usr/bin/env python3
"""python3 tools/pr-validation-test.py: checks tools/pr-validation.py against the PR template."""

import importlib.util
import pathlib
import secrets

ROOT = pathlib.Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("pr_validation", ROOT / "tools/pr-validation.py")
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)

template = (ROOT / ".github/pull_request_template.md").read_text()
ticked = template.replace("- [ ]", "- [x]")

assert mod.problems(template), "the untouched template must fail"
assert any("Unticked" in p for p in mod.problems(template))
assert mod.problems(ticked) == [], mod.problems(ticked)
assert mod.problems(ticked.replace("\n", "\r\n")) == [], "CRLF bodies from the web editor must pass"
assert mod.problems("") == ["The `## Validation` section of the PR template is missing."]
one_unticked = ticked.replace("- [x] Targets", "- [ ] Targets", 1)
assert len(mod.problems(one_unticked)) == 1
assert mod.problems("## Validation\n"), "an empty checklist must fail"
shortened = "\n".join(line for line in ticked.splitlines() if "- [x] Targets" not in line)
assert [p for p in mod.problems(shortened) if p.startswith("Missing: Targets")], "a dropped item must fail"
noted = ticked.replace("`dev`, not `main`", "`dev`, not `main` N/A: release PR", 1)
assert mod.problems(noted) == [], "a note after an item still counts"
reworded = ticked.replace("- [x] Targets `dev`", "- [x] Aims at `dev`", 1)
assert mod.problems(reworded) == [], "an item the template reworded since still counts"

# Secrets: built at run time, so this file holds no secret-shaped string for the check itself to find.
real = "cdy_mcp_" + secrets.token_hex(32)
assert mod.body_problems(f"token {real}") == ["Secret (Codync MCP token) in the PR description, line 1: mask it (at most a prefix like cdy_mcp_••••) and revoke it"]
assert real not in "".join(mod.body_problems(real)), "the secret itself is never printed"
for masked in ("cdy_mcp_••••", "cdy_mcp_<redacted>", "cdy_mcp_" + "0" * 64, "sk-" + "x" * 40, "AKIA" + "IOSFODNN7EXAMPLE"):
    assert mod.body_problems(masked) == [], masked
assert mod.body_problems(f"{real} # secret-scan: allow") == []
patch = f"@@ -1,2 +1,3 @@\n line one\n-gone\n+key = '{real}'\n+fine"
assert mod.file_problems([{"filename": "a.txt", "status": "modified", "patch": patch}]) == [
    'Secret (Codync MCP token) at a.txt:2: remove it and revoke it (add "secret-scan: allow" only to a made-up one)']
assert mod.secrets("-----BEGIN " + "PRIVATE KEY-----") == ["private key"]
assert mod.secrets('pem: "-----BEGIN ' + 'PRIVATE KEY-----\\n" + btoa(bytes)') == [], "a key built at run time is no secret"

# Images and videos: only in the folders that hold them on purpose.
def media(name, status="added"):
    return mod.file_problems([{"filename": name, "status": status}])

assert media("docs/screenshots/new.png") and media("apps/desktop/src/shot.JPG") and media("x.mov", "renamed")
for kept in ("web/public/screens/a.webp", "marketing/app-store-screenshots/public/a.png", "docs/images/releases/a.png",
             "apps/ios/Resources/Assets.xcassets/AppIcon.appiconset/image.png", "apps/desktop/resources/icon.png",
             "apps/desktop/src/renderer/assets/gmail.png", "host/crates/agent/assets/icon.png",
             "apps/android/app/src/main/res/drawable/a.webp", "apps/ios/Kit/Sources/CodyncUI/Resources/a.mp4"):
    assert media(kept) == [], kept
assert media("docs/screenshots/old.png", "modified") == [] and media("docs/screenshots/old.png", "removed") == []
print("ok")
