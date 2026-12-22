#!/usr/bin/env python3
"""What a talk between agents costs: forks of a warm chat, of one that was quiet for over an hour, and of a thread.

Bots on real agents are given a long chat, then a small one asks each of them something, right away and again once
their cache has expired. Every answer comes from a fork, so the forks' own model calls are what the talk costs. The
last step has each chat answer the user itself, which shows whether it reads back what its cold fork wrote.

Run it on a disposable host whose output goes to a file, and keep that host for `report`:
    CODYNC_HOME=/tmp/eval-home host/target/debug/codync-host serve --port 19555 > /tmp/eval-host.log
    tools/conversation-eval/usage.py measure --home /tmp/eval-home --quiet 70
    tools/conversation-eval/usage.py report --home /tmp/eval-home --log /tmp/eval-host.log
`measure` takes the quiet minutes and about fifteen more. The minutes go into <home>/usage.json as it goes, so a run
that was cut off goes on with `--resume`.
"""
import argparse
import json
import random
import re
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import session_usage  # noqa: E402
from eval_host import Host, until  # noqa: E402

WORDS = ("amber basin cedar delta ember fjord grove harbor inlet jetty kiln ledge meadow north orchard pier quarry ridge "
         "shore timber upland valley willow yard zenith bridge canal depot engine ferry gauge hatch iron joint kettle "
         "lantern mast nickel oar pulley quill rope sail tide usher vane wharf yoke").split()
# Neither runs a memory pass over what it is given to read here.
QUIET = {"connectors": [], "skills": [], "notify": False, "mode": "auto", "sharedMemory": False,
         "rememberPerson": False, "dreamIdleMinutes": 1440, "dreamBatch": 100}
ASK = "What is the code word of part 2? Answer with the word alone, and do not look anything up."


def part(number, tokens):
    """One part of the long read, about `tokens` tokens, with its code word on the first line."""
    pick = random.Random(number)
    said = [f"Part {number}. Its code word is {pick.choice(WORDS)}-{pick.randint(100, 999)}."]
    for n in range(tokens // 20):
        a, b, c, d = pick.sample(WORDS, 4)
        said.append(f"{n:04} The {a} by the {b} moved {pick.randint(2, 90)} steps past the {c}, toward the {d}.")
    return "\n".join(said)


class Run:
    def __init__(self, host, model):
        self.host, self.model = host, model
        self.path = host.home / "usage.json"
        self.state = json.loads(self.path.read_text()) if self.path.exists() else {"bots": {}, "marks": {}}

    def save(self):
        self.path.write_text(json.dumps(self.state, indent=1))

    def mark(self, name):
        """`name` begins now; answers whether it hadn't yet."""
        if name in self.state["marks"]:
            return False
        self.state["marks"][name] = time.time()
        self.save()
        print(time.strftime("%H:%M:%S"), name, flush=True)
        return True

    def bot(self, name, backend, **more):
        if name not in self.state["bots"]:
            about = {"name": name, "backend": backend, **QUIET, **more}
            if backend == "claude" and self.model:
                about["model"] = self.model
            self.state["bots"][name] = self.host.call("createBot", about)["bot"]["id"]
            self.save()
        return self.state["bots"][name]

    def read(self, name, parts, tokens, pasted):
        """Gives `name` a long chat: files it reads, or the text itself where the agent cuts what a tool gives back."""
        bot = self.state["bots"][name]
        folder = self.host.home / "reading"
        folder.mkdir(exist_ok=True)
        for number in range(1, parts + 1):
            path = folder / f"part-{number}.md"
            path.write_text(part(number, tokens))
            if pasted:
                text = path.read_text()
                self.host.say(bot, {"text": f"Keep this in mind and reply with the word ok alone.\n\n{text}", "pasted": [text]})
            else:
                self.host.say(bot, f"Read all of {path} in one go with your Read tool, then reply with the word ok alone.")

    def ask(self, asker, names):
        """`asker` asks each of `names`, and waits until every fork and the asker are done."""
        bots = self.state["bots"]
        listed = ", ".join(f"{name} (bot:{bots[name]})" for name in names)
        self.host.send(bots[asker], f"With send_message, ask each of these bots this, word for word: \"{ASK}\" "
                                    f"The bots: {listed}. Then end your turn. When all have answered, tell me the answers.")
        self.settled(names)

    def settled(self, names, wait=900):
        """Until nothing works any more, for ten seconds on end."""
        time.sleep(5)
        calm = [time.time()]

        def quiet():
            rows = self.host.snapshot().values()
            if any(r.get("status") in ("working", "needsYou") for r in rows) or self.talking():
                calm[0] = time.time()
            return time.time() - calm[0] > 10

        until(quiet, wait, f"still at work: {names}", every=2)

    def talking(self):
        rows = self.host.snapshot().values()
        return any(chat.get("status") == "working" for r in rows for chat in r.get("groupChats") or [])


def measure(args):
    run = Run(Host(args.home, args.port), args.model)
    backends = args.backends.split(",")
    names = []
    if "claude" in backends:
        # Over 100k tokens a resting chat is condensed, unless the user turned that off.
        run.bot("Quill", "claude", idleCompaction=False)
        run.bot("Quince", "claude")
        names += ["Quill", "Quince"]
    if "codex" in backends:
        run.bot("Cobalt", "codex")
        names.append("Cobalt")
    run.bot("Asker", "claude" if "claude" in backends else "codex")
    if run.mark("read"):
        for name in names:
            codex = name == "Cobalt"
            run.read(name, args.parts, args.tokens // (2 if codex else 1), pasted=codex)
        run.settled(names)
    if run.mark("warm"):
        run.ask("Asker", names)
    if "claude" in backends and run.mark("thread"):
        folder = run.host.home / "reading"
        run.host.say(run.bot("Foreman", "claude"), (
            f"Hand this to a thread of yours with add_task: \"Read {folder}/part-1.md, part-2.md and part-3.md in full with "
            "your Read tool, one call each, then report the code word of each.\" End your turn after that."))
        run.settled(["Foreman"])
        run.mark("ask the thread")
        run.host.say(run.state["bots"]["Foreman"], (
            "Ask that thread with send_message what the last line of part 3 says. Tell me once it answered."))
        run.settled(["Foreman"])
    if run.mark("quiet"):
        run.save()
    rest = run.state["marks"]["quiet"] + args.quiet * 60 - time.time()
    if rest > 0:
        time.sleep(rest)
    if run.mark("cold"):
        run.ask("Asker", names)
    if "claude" in backends and run.mark("ask the thread, cold"):
        run.host.say(run.state["bots"]["Foreman"], (
            "Ask that thread with send_message what the first line of part 1 says. Tell me once it answered."))
        run.settled(["Foreman"])
    if run.mark("own turn"):
        for name in names:
            run.host.say(run.state["bots"][name], "Reply with the word ok alone.")
        run.settled(names)
    run.mark("done")


USAGE = re.compile(r"^(\S+Z).*turn usage bot=(\S+) session=\"?([^\"\s]+)")


def report(args):
    home = Path(args.home)
    state = json.loads((home / "usage.json").read_text())
    folder = session_usage.as_folder(str(home.resolve()))
    calls = {**session_usage.claude(lambda name: folder in name), **session_usage.codex(lambda name: folder in name)}
    marks = sorted(state["marks"].items(), key=lambda m: m[1])
    names = {bot: name for name, bot in state["bots"].items()}
    print(f"{'step':22} {'who':26} {'calls':>5} {'first call':>10} {'cached':>7} {'written':>8} {'cost':>9}")
    seen = set()
    for line in Path(args.log).read_text(errors="replace").splitlines():
        found = USAGE.match(re.sub(r"\x1b\[[0-9;]*m", "", line))
        if not found or found[3] not in calls:
            continue
        ended, bot, session = session_usage.stamp(found[1]), found[2], found[3]
        own = [c for c in calls[session] if (session, c.at) not in seen and c.at <= ended + 5]
        seen.update((session, c.at) for c in own)
        if not own:
            continue
        step = [name for name, at in marks if at <= own[0].at] or ["-"]
        fork = "fork of " if bot.startswith("groupchat-") else "thread " if bot.startswith("thread-") else ""
        who = fork + (names.get(bot.rsplit(".", 1)[-1]) or bot.rsplit(".", 1)[-1][:14])
        first = own[0]
        print(f"{step[-1]:22} {who:26} {len(own):>5} {first.total:>10} {first.read / first.total:>7.0%} "
              f"{first.write:>8} {sum(map(session_usage.cost, own)):>9.0f}")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    steps = p.add_subparsers(dest="step", required=True)
    m = steps.add_parser("measure")
    m.add_argument("--home", required=True, help="the disposable host's CODYNC_HOME")
    m.add_argument("--port", type=int, default=19555)
    m.add_argument("--backends", default="claude,codex")
    m.add_argument("--model", default="", help="the model of the Claude bots (default: the agent's own)")
    m.add_argument("--parts", type=int, default=6, help="how many parts each chat reads")
    m.add_argument("--tokens", type=int, default=18000, help="the tokens of a part")
    m.add_argument("--quiet", type=float, default=70, help="minutes without a word before the cold round")
    m.set_defaults(run=measure)
    r = steps.add_parser("report")
    r.add_argument("--home", required=True)
    r.add_argument("--log", required=True, help="the file the host's output went to")
    r.set_defaults(run=report)
    args = p.parse_args()
    args.run(args)


if __name__ == "__main__":
    main()
