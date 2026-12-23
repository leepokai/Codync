#!/usr/bin/env python3
"""Tell Xcode which Swift package plugins we reviewed (tools/swift-plugins.json), so it runs those and refuses others.

    tools/trust-swift-plugins.py

A plugin runs code on the computer that builds, so Xcode asks before it runs one, and a build from the command line
can't answer. Xcode keeps the answers in ~/Library/org.swift.swiftpm/security/plugins.json: a package, a plugin and the
package's commit. This adds our reviewed ones there; at any other commit, or for any other plugin, the build stops at
"Validate plug-in". tools/xcodebuild.sh, the iPhone workflows and Xcode Cloud run it before they build
(docs/guides/dependency-updates.md#package-plugins).

Runs on the Python that ships with Xcode (3.9), all Xcode Cloud is sure to have.
"""

import fcntl
import json
import os
import pwd
import sys
import tempfile
from pathlib import Path

REVIEWED = Path(__file__).resolve().with_name("swift-plugins.json")
# What Xcode stores for a plugin; the reviewed list's other keys are for people.
KEYS = ("fingerprint", "packageIdentity", "targetName")


def xcode_home():
    """The home folder Xcode reads: the account's, whatever $HOME says, unless CoreFoundation is told another."""
    return Path(os.environ.get("CFFIXED_USER_HOME") or pwd.getpwuid(os.getuid()).pw_dir)


def store(home):
    """Where Xcode keeps its list, under `home`."""
    return home / "Library/org.swift.swiftpm/security/plugins.json"


def merged(reviewed, trusted):
    """Xcode's list with ours in front: it reads only the first entry of a plugin, and another checkout, or a click on
    Trust in Xcode, may have put one there at another commit. Nothing already trusted is dropped."""
    ours = [{key: entry[key] for key in KEYS} for entry in reviewed]
    return ours + [entry for entry in trusted if entry not in ours]


def trust(reviewed, path):
    """Adds `reviewed` to the list at `path`, one process at a time; writes nothing when it is already there."""
    path.parent.mkdir(parents=True, exist_ok=True)
    folder = os.open(path.parent, os.O_RDONLY)
    try:
        fcntl.flock(folder, fcntl.LOCK_EX)  # Builds in several worktrees start at once.
        trusted = json.loads(path.read_text()) if path.exists() else []
        if not isinstance(trusted, list):
            raise ValueError("not a list")
        wanted = merged(reviewed, trusted)
        if wanted == trusted:
            return
        # Renamed into place, so a build reading it never sees half a file.
        with tempfile.NamedTemporaryFile("w", dir=path.parent, prefix=".plugins-", delete=False) as new:
            json.dump(wanted, new, indent=2)
        os.replace(new.name, path)
    finally:
        os.close(folder)


def main():
    reviewed = json.loads(REVIEWED.read_text())  # tools/check-swift-pins.py checks what it holds.
    path = store(xcode_home())
    try:
        trust(reviewed, path)
    except ValueError as error:
        sys.exit(f"trust-swift-plugins: {path} isn't a list Xcode wrote ({error}), so it was left as it is: look at it, "
                 "move it away and build again")


if __name__ == "__main__":
    main()
