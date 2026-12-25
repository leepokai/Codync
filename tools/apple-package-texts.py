#!/usr/bin/env python3
"""Write what iOS and macOS read from an app's package by themselves, in every language of the catalogs.

    python3 tools/apple-package-texts.py          run by a target's build phase (apps/project.yml)

A permission's reason, a shortcut, what Siri hears and a widget's settings are shown by iOS, in the phone's language, from
`<language>.lproj` in the package: the phrases of the App Intents and the reasons in the Info.plist. An app with a
folder for the phone's language also gets iOS's own controls (Copy, Cancel, a date picker) and errors in it. The badge of
Codync Screen on a Mac finds its phrases there too, in the Mac's language: that helper has no catalogs of its own.
`tools/interface-text.mjs` fails a text of those that is no phrase.
"""
import json
import os
import plistlib
import re
import sys
from pathlib import Path

APPS = Path(__file__).resolve().parent.parent / "apps"
CATALOGS = APPS / "ios/Kit/Sources/CodyncKit/Resources/Languages"
# The folders whose files have the texts, and what stands in a file that has one.
IPHONE = ["ios/App", "ios/Kit/Sources", "ios/Share", "ios/Views", "ios/Widgets"], "import AppIntents"
MAC_HELPER = ["screen-macos"], "L10n.tr("


def written(folders, marker, phrases):
    """The phrases those files write. A place is `\\(\\.$bot)` in Swift, `${bot}` in the package and the catalogs."""
    found = set()
    for path in (path for folder in folders for path in (APPS / folder).rglob("*.swift")):
        text = path.read_text(encoding="utf-8")
        if marker in text:
            found |= {re.sub(r"\\\(\\?\.\$?(\w+)\)", r"${\1}", literal) for literal in re.findall(r'"((?:[^"\\\n]|\\.)+)"', text)}
    return sorted(found & phrases.keys())


def reasons(environment):
    """Why the target asks for each permission, by its Info.plist key."""
    prefix = "INFOPLIST_KEY_"
    return {name.removeprefix(prefix): text for name, text in environment.items() if name.startswith(prefix) and name.endswith("UsageDescription")}


def write(path, table):
    """A `.strings` file as Xcode builds one; left alone while it is the same, so nothing is signed again."""
    content = plistlib.dumps(table, fmt=plistlib.FMT_BINARY)
    if not path.exists() or path.read_bytes() != content:
        path.write_bytes(content)


def main():
    package = Path(os.environ["TARGET_BUILD_DIR"], os.environ["UNLOCALIZED_RESOURCES_FOLDER_PATH"])
    catalogs = {path.stem: json.loads(path.read_text(encoding="utf-8")) for path in CATALOGS.glob("*.json")}
    folders, marker = MAC_HELPER if os.environ["PLATFORM_NAME"] == "macosx" else IPHONE
    texts, permissions = written(folders, marker, catalogs["zh-Hant"]), reasons(os.environ)
    if not texts:
        sys.exit(f"error: no phrase found beside `{marker}` in {', '.join(folders)}")
    # English has a folder too, else a device in English with a second language gets that one. `pt-BR` serves every Portuguese, as in the app.
    for language, phrases in {"en": {}, **catalogs}.items():
        folder = package / f"{language.removesuffix('-BR')}.lproj"
        folder.mkdir(parents=True, exist_ok=True)
        shown = {phrase: phrases.get(phrase, phrase) for phrase in texts}
        tables = {
            "Localizable": shown,
            "AppShortcuts": {phrase: text for phrase, text in shown.items() if "${applicationName}" in phrase},
            "InfoPlist": {name: phrases.get(text, text) for name, text in permissions.items()},
        }
        for name, table in tables.items():
            if table:
                write(folder / f"{name}.strings", table)


if __name__ == "__main__":
    main()
