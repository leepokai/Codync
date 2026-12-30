#!/usr/bin/env python3
"""OpenCode 2 as far as signing in goes, on a home of the test's own.

Its `auth` commands run through a background service, one per computer: it holds the only port (`~/port`, naming the
state folder it runs for) and registers in that folder. A command whose own folder has no service starts one, and fails
while another folder's holds the port. With `--standalone` a command keeps to itself. A login goes into the data folder's
database. Where an `auth.json` holds the logins, it is an OpenCode 1: no service, and a list that ends in their count.
"""

import json
import os
import sqlite3
import sys

HOME = os.path.expanduser("~")
DATA = os.path.join(os.environ.get("XDG_DATA_HOME") or os.path.join(HOME, ".local/share"), "opencode")
STATE = os.path.join(os.environ.get("XDG_STATE_HOME") or os.path.join(HOME, ".local/state"), "opencode")
PORT = os.path.join(HOME, "port")


def service():
    """Joins this folder's background service, or starts it."""
    if os.path.exists(PORT):
        with open(PORT, encoding="utf-8") as file:
            if file.read() != STATE:
                sys.exit("Managed service port 49374 on 127.0.0.1 is already in use")
    with open(PORT, "w", encoding="utf-8") as file:
        file.write(STATE)
    os.makedirs(STATE, exist_ok=True)
    with open(os.path.join(STATE, "service.json"), "w", encoding="utf-8") as file:
        file.write("{}")


def logins():
    os.makedirs(DATA, exist_ok=True)
    db = sqlite3.connect(os.path.join(DATA, "opencode.db"))
    db.execute("CREATE TABLE IF NOT EXISTS credential (id TEXT PRIMARY KEY, integration_id TEXT)")
    return db


args = sys.argv[1:]
first = os.path.join(DATA, "auth.json")
if args == ["auth", "login", "--help"]:
    print("USAGE\n  opencode auth login [flags] [<target>]\n\nGLOBAL FLAGS\n  --standalone    Run with a private server")
elif args[:2] == ["auth", "login"]:
    if "--standalone" not in args:
        service()
    with logins() as saved:
        saved.execute("INSERT OR REPLACE INTO credential VALUES ('cred_1', 'acme')")
elif args == ["auth", "list"] and os.path.exists(first):
    with open(first, encoding="utf-8") as file:
        print(f"{len(json.load(file))} credentials")
elif args == ["auth", "list"]:
    service()
    rows = logins().execute("SELECT integration_id FROM credential").fetchall()
    print("\n".join(row[0] for row in rows) or "No authenticated integrations")
else:
    sys.exit(f"not in this stand-in: {args}")
