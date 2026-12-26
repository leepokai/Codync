#!/usr/bin/env python3
"""python3 tools/session-usage-test.py: checks whose tools/session_usage.py says a call is, and what it costs."""
import json
import os
import pathlib
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from session_usage import Call, claude, cost  # noqa: E402

# 100 tokens of plain input, 1,000 read from the cache, 10 written for five minutes and 20 for an hour.
for model, read in {
    "claude-opus-5-6": 50, "claude-sonnet-5-5": 50, "claude-fable-5-2": 25, "claude-mythos-5-1": 25,
    "claude-haiku-5-5": 100, "claude-haiku-5-5-20261001": 100, "claude-opus-5": 100, "claude-sonnet-4-6": 100, "": 100,
}.items():
    assert abs(cost(Call(0, 1130, 1000, 30, 20, model)) - (100 + read + 12.5 + 40)) < 1e-6, model


def said(message, tokens, **more):
    """A record of a model call as Claude Code logs it: one for each part of what the model said."""
    return {"message": {"role": "assistant", "id": message, "model": "claude-opus-5-6", "usage": {"input_tokens": tokens}},
            "timestamp": "2026-12-24T00:00:00.000Z", **more}


# A fork's file opens with its parent's calls, and either of the two may be read first.
for parent, fork in (("a", "b"), ("b", "a")):
    with tempfile.TemporaryDirectory() as home:
        os.environ["HOME"] = home
        folder = pathlib.Path(home, ".claude/projects/-work")
        folder.mkdir(parents=True)
        logs = {fork: [said("one", 1000, requestSessionId=parent), said("two", 20)],
                parent: [said("one", 1000), said("one", 1000), said("three", 30)]}
        for session, records in logs.items():
            (folder / f"{session}.jsonl").write_text("\n".join(map(json.dumps, records)))
        sizes = {session: [call.total for call in calls] for session, calls in claude("-work".__eq__).items()}
        assert sizes == {parent: [1000, 30], fork: [20]}, sizes
