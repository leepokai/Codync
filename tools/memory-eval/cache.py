#!/usr/bin/env python3
"""How well bots' prompt cache holds, read from the harnesses' own session logs (tools/session_usage.py).

Each session file is one conversation; each API call in it is counted once. Other harnesses aren't read; the host's
`turn usage` log covers any harness whose adapter reports cached tokens.
Usage: tools/memory-eval/cache.py [workspace-part ...]
A part matches the workspace path with every non-alphanumeric character as "-", the way Claude Code names its
folders (default: the bots of ~/.codync and ~/.codync-dev).
"""
import sys
from collections import Counter
from pathlib import Path
from statistics import mean, median

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import session_usage  # noqa: E402

# Claude on a subscription writes 1-hour entries; extra usage or an API key gets 5 minutes. The "1-hour writes"
# line shows which one an account got.
LIFE = 3600
PARTS = sys.argv[1:] or ['-codync-bots-', '-codync-dev-bots-']


def wanted(folder):
    return any(part in folder for part in PARTS)


def conversations(sessions):
    """The calls of each conversation, each with the seconds since the one before it (none for the first)."""
    return [[(call, before and call.at - before.at) for before, call in zip([None, *calls], calls)]
            for calls in sessions.values() if calls]


def pct(x):
    return f'{100 * x:5.1f}%'


def hits(rows):
    """How much of the input of `rows` was read from the cache."""
    return sum(call.read for call, _ in rows) / sum(call.total for call, _ in rows)


def report(name, sessions, priced):
    if not sessions:
        print(f'{name}: no sessions found\n')
        return
    every = [row for rows in sessions for row in rows]

    def warm(rows):
        return [row for row in rows if row[1] is not None and row[1] <= LIFE]

    causes = Counter('first call' if gap is None else 'after the cache expired' if gap > LIFE else 'mid-session miss'
                     for call, gap in every if call.read < call.total / 2)
    total = sum(call.total for call, _ in every)

    def line(label, rows, each):
        per = [hits(rows) for rows in each if rows]
        spread = f'{pct(mean(per)):>11}  {pct(median(per)):>9}' if per else ''
        per_call = pct(mean(call.read / call.total for call, _ in rows)) if rows else ''
        return f'{label:<22} {pct(hits(rows) if rows else 0):>9}  {per_call:>8}  {spread}'

    print(f'{name}: {len(sessions)} conversations, {len(every)} calls, {total / 1e6:.2f}M input tokens')
    print(f"{'hit rate':<22} {'by tokens':>9}  {'per call':>8}  {'per session':>11}  {'median':>9}")
    print(line('in a conversation', warm(every), [warm(rows) for rows in sessions]))
    print(line('every call', every, sessions))
    print(f'cold calls (under half read from cache): {dict(causes)}')
    if priced:
        w1h, write = sum(call.written_1h for call, _ in every), sum(call.write for call, _ in every)
        print(f'1-hour writes: {pct(w1h / max(write, 1))} of cache writes; input cost vs. uncached: '
              f'{pct(sum(session_usage.cost(call) for call, _ in every) / total)}')
    print()


report('Claude', conversations(session_usage.claude(wanted)), priced=True)
report('Codex', conversations(session_usage.codex(wanted)), priced=False)
print('"in a conversation" leaves out each first call and calls more than an hour after the previous one.')
