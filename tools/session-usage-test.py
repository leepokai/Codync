#!/usr/bin/env python3
"""python3 tools/session-usage-test.py: checks what tools/session_usage.py makes of a call's cost."""
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from session_usage import Call, cost  # noqa: E402

# 100 tokens of plain input, 1,000 read from the cache, 10 written for five minutes and 20 for an hour.
for model, read in {
    "claude-opus-5-6": 50, "claude-sonnet-5-5": 50, "claude-fable-5-2": 25, "claude-mythos-5-1": 25,
    "claude-haiku-5-5": 100, "claude-haiku-5-5-20261001": 100, "claude-opus-5": 100, "claude-sonnet-4-6": 100, "": 100,
}.items():
    assert abs(cost(Call(0, 1130, 1000, 30, 20, model)) - (100 + read + 12.5 + 40)) < 1e-6, model
