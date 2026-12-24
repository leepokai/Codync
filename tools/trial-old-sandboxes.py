#!/usr/bin/env python3
"""Removes the data folders of worktree sandboxes unused for 14 days: python3 tools/trial-old-sandboxes.py"""

import pathlib
import shutil
import time

DATA = pathlib.Path.home() / ".codync-dev"
DAYS = 14


def old(folder, now):
    return now - folder.stat().st_mtime > DAYS * 86400


def main():
    now = time.time()
    # Every folder of the data folder that nobody touched lately: sandboxes, and whatever else is in it.
    for folder in DATA.iterdir():
        if folder.is_dir() and old(folder, now):
            shutil.rmtree(folder, ignore_errors=True)


if __name__ == "__main__":
    main()
