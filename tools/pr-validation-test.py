#!/usr/bin/env python3
"""python3 tools/pr-validation-test.py: checks tools/pr-validation.py against the PR template."""

import importlib.util
import pathlib

ROOT = pathlib.Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("pr_validation", ROOT / "tools/pr-validation.py")
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)

template = (ROOT / ".github/pull_request_template.md").read_text()
ticked = template.replace("- [ ]", "- [x]")

assert mod.checklist_problems(template), "the untouched template must fail"
assert any("Unticked" in p for p in mod.checklist_problems(template))
assert mod.checklist_problems(ticked) == [], mod.checklist_problems(ticked)
assert mod.checklist_problems(ticked.replace("\n", "\r\n")) == [], "CRLF bodies from the web editor must pass"
assert mod.checklist_problems("") == ["The `## Validation` section of the PR template is missing."]
one_unticked = ticked.replace("- [x] Targets", "- [ ] Targets", 1)
assert len(mod.checklist_problems(one_unticked)) == 1
assert mod.checklist_problems("## Validation\n"), "an empty checklist must fail"
shortened = "\n".join(line for line in ticked.splitlines() if "- [x] Targets" not in line)
assert [p for p in mod.checklist_problems(shortened) if p.startswith("Missing: Targets")], "a dropped item must fail"
noted = ticked.replace("`dev`, not `main`", "`dev`, not `main` N/A: release PR", 1)
assert mod.checklist_problems(noted) == [], "a note after an item still counts"
reworded = ticked.replace("- [x] Targets `dev`", "- [x] Aims at `dev`", 1)
assert mod.checklist_problems(reworded) == [], "an item the template reworded since still counts"

# The title: commit-msg-test.mjs tests the rules, this that they are reached and explained.
assert mod.title_problems("fix(host): keep the queue", "dev") == []
assert mod.title_problems("release: 2.61.2", "main") == []
bad = mod.title_problems("bugfix: keep the queue", "dev")
assert len(bad) == 1 and "type(scope)" in bad[0] and "Edit the title" in bad[0], bad

# Secrets: built at run time, so this file holds no secret-shaped string for the check itself to find.
# Fixed rather than random, so a draw without digits never makes the test flaky.
mixed = "".join(c + d for c, d in zip("aBcDeFgHiJkLmNoPqRsT", "1234567890" * 2))
real = "cdy_mcp_" + "0123456789abcdef" * 4
assert mod.body_secrets(f"token {real}") == ["Secret (Codync MCP token) in the PR description, line 1: mask it (at most a prefix like cdy_mcp_••••) and revoke it"]
assert real not in "".join(mod.body_secrets(real)), "the secret itself is never printed"
for masked in ("cdy_mcp_••••", "cdy_mcp_<redacted>", "cdy_mcp_" + "0" * 64, "sk-" + "x" * 40, "AKIA" + "IOSFODNN7EXAMPLE"):
    assert mod.body_secrets(masked) == [], masked
assert mod.body_secrets(f"{real} # secret-scan: allow") == []
patch = f"@@ -1,2 +1,3 @@\n line one\n-gone\n+key = '{real}'\n+fine"
assert mod.file_problems([{"filename": "a.txt", "status": "modified", "patch": patch}]) == [
    'Secret (Codync MCP token) at a.txt:2: remove it and revoke it (add "secret-scan: allow" only to a made-up one)']
for kind, value in (("OpenAI/Anthropic key", "sk-" + "ant-" + mixed),
                    ("Clerk secret key", "sk_" + "live_" + mixed),
                    ("GitHub token", "gh" + "p_" + mixed[:36]),
                    ("Slack token", "xox" + "b-" + mixed[:12]),
                    ("AWS access key", "AK" + "IA" + "Q3EGRB7XKN2M4P6T")):
    assert mod.secrets(value) == [kind], (kind, mod.secrets(value))
big = [{"filename": "big.json", "status": "added", "changes": 9000}, {"filename": "a.png", "status": "added", "changes": 0}]
assert mod.unscanned(big) == ["big.json"] and mod.file_problems(big[:1]) == [], "a diff GitHub won't serve warns, not fails"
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
assert media("docs/screenshots/new.webm") and media("marketing/app-store-screenshots/shot.png")
assert media("docs/screenshots/old.png", "modified") == [] and media("docs/screenshots/old.png", "removed") == []

# A UI change shows a screenshot, unless its item says N/A.
assert any(text.startswith(mod.UI_ITEM) for text in mod.required()), "the template's UI item must start with UI_ITEM"
view = [{"filename": "apps/ios/Kit/Sources/CodyncUI/ChatView.swift", "status": "modified"}]
missing = mod.screenshot_problems(ticked, view)
assert len(missing) == 1 and "N/A: <why>" in missing[0]
for picture in ("![after](https://github.com/user-attachments/assets/0a1b)", '<img width="300" src="x">',
                "https://github.com/user-attachments/assets/0a1b-2c3d", "https://example.com/after.MOV",
                "https://private-user-images.githubusercontent.com/1/2.png?jwt=x"):
    assert mod.screenshot_problems(ticked + "\n" + picture, view) == [], picture
na = ticked.replace("- [x] UI change", "- [x] UI change N/A: refactor, nothing visible changes", 1)
assert mod.screenshot_problems(na, view) == [], "N/A on the UI item passes"
failed_upload = ticked.replace("- [x] UI change", "- [x] UI change Screenshot N/A: can't upload: gh has no --attach here", 1)
assert mod.screenshot_problems(failed_upload, view) == [], "a picture that can't be uploaded, with its reason, passes"
assert "--attach" in missing[0] and "can't upload" in missing[0], "the error says how to upload and what to write if it fails"
assert mod.screenshot_problems(ticked.replace("### Notes", "### Notes\n<!-- ![x](y.png) -->"), view), "a commented-out image doesn't count"
for code in ("`![x](https://example.com/a.png)`", "```\n![x](https://example.com/a.png)\n```",
             "~~~md\n<img src=\"a.png\">\n~~~"):
    assert mod.screenshot_problems(ticked + "\n" + code, view), f"an image in code doesn't count: {code}"
inline_fence = "```npm test``` runs first.\n\n![after](https://github.com/user-attachments/assets/0a1b)\n\n```\nlog\n```"
assert mod.screenshot_problems(ticked + "\n" + inline_fence, view) == [], "a triple-backtick inline span opens no fence"
fenced_crlf = (ticked + "\n```\n![x](https://example.com/a.png)\n```\nafter").replace("\n", "\r\n")
assert mod.screenshot_problems(fenced_crlf, view), "an image in a fenced block of a CRLF body doesn't count"
assert mod.screenshot_problems(ticked + "\n```\ncode\n```\n![after](https://example.com/a.png)", view) == []
bold = ticked.replace("- [x] UI change", "- [x] **UI change**", 1)
assert bold != ticked and mod.screenshot_problems(bold, view), "an emphasised UI item is still checked"
for other in ("host/src/hub.rs", "host/src/tui/app/tests.rs", "host/src/tui/l10n_tests.rs",
              "docs/guides/a.md", "apps/desktop/src/renderer/client/host.ts",
              "apps/desktop/src/renderer/lib/a.test.ts", "apps/ios/Kit/Tests/CodyncKitTests/a.swift",
              "apps/android/app/src/test/kotlin/A.kt", "web/content/docs/a.mdx"):
    assert mod.screenshot_problems(ticked, [{"filename": other, "status": "modified"}]) == [], other
for ui in ("apps/android/design/src/main/kotlin/a/Controls.kt", "apps/desktop/src/renderer/views/Chat.tsx",
           "host/src/tui/app/bot.rs", "web/app/components/phone.tsx", "apps/ios/Widgets/A.swift"):
    assert mod.screenshot_problems(ticked, [{"filename": ui, "status": "modified"}]), ui
print("ok")
