"""What each session of Claude Code and Codex read and wrote, from the logs they keep themselves.

Claude Code: ~/.claude/projects/<folder>/<session>.jsonl. A forked session's file repeats its parent's calls.
Codex: ~/.codex/sessions/**/rollout-*.jsonl. A fork's file holds only its own calls and names its parent.
"""
import glob
import json
import os
import re
from collections import namedtuple
from datetime import datetime

# One model call. `at`: seconds since the epoch; `read`, `write` and `written_1h`: tokens read from the cache, written
# to it, and written for an hour; `total`: the whole input.
Call = namedtuple("Call", "at total read write written_1h model")

# What a token read from the cache costs against one of plain input, for the Claude models that aren't at 0.1
# (platform.claude.com/docs/en/about-claude/pricing).
READ = {"opus-5-5": 0.05, "opus-5-6": 0.05, "sonnet-5-5": 0.05, "sonnet-5-6": 0.05,
        "fable-5-1": 0.025, "fable-5-2": 0.025, "mythos-5-1": 0.025, "mythos-5-2": 0.025}


def stamp(text):
    return datetime.fromisoformat(text.replace("Z", "+00:00")).timestamp()


def lines(path):
    with open(path, errors="replace") as file:
        for line in file:
            try:
                yield json.loads(line)
            except ValueError:  # a line still being written
                continue


def claude(folder_has):
    """{session: its own calls} of the sessions whose folder's name `folder_has` accepts: a call that several files hold
    belongs to the oldest one (a fork is newer than what it copied)."""
    seen, sessions = set(), {}
    paths = [p for p in glob.glob(os.path.expanduser("~/.claude/projects/*/*.jsonl"))
             if folder_has(os.path.basename(os.path.dirname(p)))]
    for path in sorted(paths, key=lambda p: os.stat(p).st_birthtime if hasattr(os.stat(p), "st_birthtime") else 0):
        calls = []
        for record in lines(path):
            message = record.get("message") if isinstance(record, dict) else None
            if not isinstance(message, dict) or message.get("role") != "assistant" or "usage" not in message:
                continue
            key = message.get("id") or record.get("uuid")
            if key in seen:
                continue
            seen.add(key)
            u = message["usage"]
            read, write = u.get("cache_read_input_tokens") or 0, u.get("cache_creation_input_tokens") or 0
            total = read + write + (u.get("input_tokens") or 0)
            hour = (u.get("cache_creation") or {}).get("ephemeral_1h_input_tokens") or 0
            if total:
                calls.append(Call(stamp(record["timestamp"]), total, read, write, hour, message.get("model", "")))
        sessions[os.path.basename(path).removesuffix(".jsonl")] = calls
    return sessions


def codex(folder_has):
    """{session: its own calls}, of the sessions that ran in a folder `folder_has` accepts. OpenAI caches by itself and
    charges nothing to write."""
    sessions = {}
    for path in glob.glob(os.path.expanduser("~/.codex/sessions/**/rollout-*.jsonl"), recursive=True):
        calls, session, last = [], None, None
        for record in lines(path):
            payload = record.get("payload") or {}
            if record.get("type") == "session_meta":
                if not folder_has(as_folder(payload.get("cwd", ""))):
                    break
                session = session or payload.get("id")
            elif record.get("type") == "event_msg" and payload.get("type") == "token_count" and payload.get("info"):
                total = payload["info"]["total_token_usage"]["total_tokens"]
                u = payload["info"]["last_token_usage"]
                if total != last and u["input_tokens"]:  # the same usage is reported more than once
                    calls.append(Call(stamp(record["timestamp"]), u["input_tokens"], u["cached_input_tokens"], 0, 0, ""))
                last = total
        if session:
            sessions[session] = calls
    return sessions


def as_folder(path):
    """A path the way Claude Code names its folders."""
    return re.sub(r"[^A-Za-z0-9]", "-", path)


def cost(call):
    """The call's input in tokens of plain input, at its model's list prices: what is read from the cache by `READ`, 1.25
    for what is written for five minutes, 2 for an hour."""
    read = next((price for name, price in READ.items() if name in call.model), 0.1)
    return call.total - call.read - call.write + read * call.read + 1.25 * (call.write - call.written_1h) + 2 * call.written_1h
