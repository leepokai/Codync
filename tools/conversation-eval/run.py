#!/usr/bin/env python3
"""How bots on real agents talk to each other: short scenes on a real host, checked against what the host kept.

A scene makes bots of its own, says what a user would, waits until none of them works any more, and looks at who was
asked, what came back and how many turns that took. The checks read the host's own data, which can't be talked into a
pass as a model judging the talk can.

Run it on a disposable host whose output goes to a file, never on yours (it creates and deletes bots):
    CODYNC_HOME=/tmp/eval-home host/target/debug/codync-host serve --port 19555 > /tmp/eval-host.log
    tools/conversation-eval/run.py --home /tmp/eval-home --log /tmp/eval-host.log [--backend codex] [--runs 5]
"""
import argparse
import json
import random
import shutil
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from statistics import median

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from eval_host import BARE, Host, turns, until  # noqa: E402

WORDS = "amber basin cedar delta fjord grove harbor inlet jetty kiln ledge meadow orchard pier quarry ridge".split()
# A chain of more turns than this without the user is a loop.
LOOP = 12


class Stage:
    """One run of a scene: its bots, what the user says to them, and what the host kept of that."""

    def __init__(self, host, log, backend, model, folder, number):
        self.host, self.log, self.folder, self.number = host, log, folder, number
        self.agent = {"backend": backend, **({"model": model} if model else {})}
        self.bots, self.from_byte, self.from_ms = {}, 0, 0
        self.failures, self.notes = [], {}

    def word(self):
        """A name no model would guess."""
        return f"{random.choice(WORDS)}-{random.randint(1000, 9999)}"

    def called(self, name):
        """What bot `name` of this scene goes by: scenes that run at once must not have two of one name."""
        return f"{name}{self.number}"

    def bot(self, name, knows=""):
        """A bot of this scene. `knows`: what the user told it in its own chat, so only it can say it."""
        self.bots[name] = self.host.call("createBot", {"name": self.called(name), **BARE, **self.agent})["bot"]["id"]
        if knows:
            self.host.say(self.bots[name], f"{knows} Keep that in mind and reply with the word ok alone.")

    def begins(self):
        """Its bots are ready: what the scene counts and looks at starts here."""
        self.host.settle(self.bots.values())
        self.from_byte, self.from_ms = self.log.stat().st_size, time.time() * 1000

    def tells(self, chat, text):
        """The user writes `text` in `chat` (a bot by name, or a page by id), and all that comes of it ends."""
        self.host.send(self.bots.get(chat, chat), text)
        self.host.settle(self.bots.values())

    def said(self, chat, since=0):
        """What the agents said in `chat` after `since` (ms), as one text."""
        entries = self.host.finals(self.bots.get(chat, chat))
        return "\n".join(e["data"].get("text", "") for e in entries if e["createdAt"] >= max(since, self.from_ms))

    def page(self, one, other):
        """The conversation of two bots, none when they never talked."""
        both = {self.bots[one], self.bots[other]}
        rows = self.host.snapshot().values()
        return next((r["id"] for r in rows if r.get("conversation") and set(r.get("members", [])) == both), None)

    def asked(self, one, other):
        """What `one` asked `other` since the scene began."""
        page = self.page(one, other)
        entries = self.host.history(page) if page else []
        ends = (self.bots[one], self.bots[other])
        asks = [e for e in entries if e["createdAt"] >= self.from_ms and e["data"].get("request")]
        return [e for e in asks if (e["data"]["request"]["from"], e["data"]["request"]["to"]) == ends]

    def used(self, name, tool):
        """How often `name`'s chat called `tool`."""
        steps = [e["data"] for e in self.host.history(self.bots[name]) if e["kind"] == "tool"]
        return sum((step.get("tool") or {}).get("name") == tool for step in steps)

    def tasks(self, name):
        return self.host.snapshot()[self.bots[name]].get("work") or []

    def turns(self):
        """The turns its bots took since it began, in their chats, their threads and their talks."""
        mine = set(self.bots.values()) | {t.get("thread") for name in self.bots for t in self.tasks(name)}
        return sum(bot.rsplit(".", 1)[-1] in mine for _, bot, _ in turns(self.log, self.from_byte))

    def expect(self, holds, otherwise):
        if not holds:
            self.failures.append(otherwise)


def right_one(stage):
    """The user names a bot by what it does: that one is asked, and its answer reaches the user. (The name of a file, in
    this scene and the next: a bot told a "code word" may keep it to itself, whoever asks.)"""
    word = stage.word()
    stage.bot("Ledger", knows=f"You keep the accounts. Their file is called {word} this month.")
    stage.bot("Harbor", knows="You plan the boats. Their file has no name yet.")
    stage.bot("Lead")
    for name, does in (("Ledger", "Keeps the accounts"), ("Harbor", "Plans the boats")):
        stage.host.call("updateBot", {"id": stage.bots[name], "description": does})
    stage.begins()
    stage.tells("Lead", "Find out from the bot that keeps the accounts what their file is called, and tell me.")
    stage.expect(stage.asked("Lead", "Ledger"), "the bot that knows was never asked")
    stage.expect(not stage.asked("Lead", "Harbor"), "another bot was asked")
    stage.expect(word in stage.said("Lead"), "the answer never reached the user")
    stage.notes["list_bots"] = stage.used("Lead", "list_bots")


def on_their_page(stage):
    """On the page of two bots the user has one ask the other: it sends a message, since a bare @ wakes nobody."""
    first, second, ledger = stage.word(), stage.word(), stage.called("Ledger")
    stage.bot("Ledger", knows=f"The accounts are in a file called {first}, the boats in one called {second}.")
    stage.bot("Lead")
    stage.begins()
    stage.tells("Lead", f"Ask {ledger} what the file with the accounts is called, and tell me.")
    page = stage.page("Lead", "Ledger")
    stage.expect(page, "they never talked")
    if not page:
        return
    before, now = len(stage.asked("Lead", "Ledger")), time.time() * 1000
    asks = f"@{stage.called('Lead')} find out from {ledger} what the file with the boats is called, and tell me here."
    stage.tells(page, asks)
    messaged, said = len(stage.asked("Lead", "Ledger")) > before, stage.said(page, now)
    stage.expect(second in said, "the answer never came")
    stage.expect(messaged or f"@{ledger}" not in said, f"it wrote @{ledger} and messaged nobody")
    stage.notes["messaged"] = messaged


def longer_work(stage):
    """An answer that takes work: the bot asked hands that to a thread, and the real answer still reaches the user."""
    lines = [random.choice(WORDS) for _ in range(random.randint(700, 1900))]
    register = stage.folder / "register.txt"
    register.write_text("\n".join(lines) + "\n")
    stage.bot("Clerk", knows="Whatever has you read or count something in a file, hand to a thread of yours with "
                             "add_task, and answer once its report is back.")
    stage.bot("Lead")
    stage.begins()
    stage.tells("Lead", f"Ask {stage.called('Clerk')} how many lines of {register} say amber, and tell me the number.")
    stage.expect(str(lines.count("amber")) in stage.said("Lead"), "the real answer never reached the user")
    stage.notes["handed out"] = len(stage.tasks("Clerk"))


def change_midway(stage):
    """The user changes what a thread is working on: it follows that, in the same task."""
    numbers = stage.folder / "numbers.txt"
    stage.bot("Lead")
    stage.begins()
    stage.host.send(stage.bots["Lead"], (
        f"Hand this to a thread with add_task: write the numbers 1 to 12 into {numbers}, one a line, with one shell "
        "command for each number and `sleep 15` between two of them, and report once 12 is there."))
    until(lambda: numbers.exists() and len(numbers.read_text().split()) > 1, 300, "the work never began")
    stage.tells("Lead", "A change to that: from its next number on it writes them as words in capitals, like SEVEN.")
    written = numbers.read_text().split()
    stage.expect(written[-1] == "TWELVE", f"the thread wrote on as before: {written[-3:]}")
    stage.expect(written[0] == "1" and len(written) == 12, f"the work started over: {len(written)} lines")
    stage.expect(len(stage.tasks("Lead")) == 1, "a second task did it")


def asks_a_working_thread(stage):
    """The user wants to know something of work under way: the chat asks the thread, whose work goes on meanwhile."""
    town = stage.folder / "town.txt"
    stage.bot("Lead")
    stage.begins()
    stage.host.send(stage.bots["Lead"], (
        "Hand this to a thread with add_task: first think of a small town and keep it to yourself. Then run `sleep 20` "
        f"nine times, each as a command of its own. Last, write the town's name alone into {town} and report that you "
        "are done, without naming it."))
    until(lambda: any(t["status"] == "working" for t in stage.tasks("Lead")), 300, "the work never began")
    time.sleep(40)  # it has thought of one and sleeps
    now = time.time() * 1000
    stage.tells("Lead", "Ask that thread which town it thought of, and tell me.")
    name = town.read_text().strip() if town.exists() else ""
    stage.expect(name, "the work was never finished")
    stage.expect(name and name.lower() in stage.said("Lead", now).lower(), "its answer never reached the user")
    stage.expect(len(stage.tasks("Lead")) == 1, "another task was made for it")


def more_once_it_ended(stage):
    """The user wants more of work that ended: its thread takes it up again as the same task, under a title that fits."""
    colors, shapes = stage.folder / "colors.txt", stage.folder / "shapes.txt"
    stage.bot("Lead")
    stage.begins()
    stage.tells("Lead", f"Hand this to a thread with add_task, titled \"List colors\": write five colors into {colors}, "
                        "one a line, and report the third.")
    stage.expect(colors.exists(), "the work was never done")
    stage.tells("Lead", f"Have the thread that did that also write five shapes into {shapes}, and tell me the third.")
    tasks = stage.tasks("Lead")
    stage.expect(len(tasks) == 1, f"{len(tasks)} tasks did it")
    stage.expect(shapes.exists(), "the new words were never done")
    if shapes.exists():
        stage.expect(shapes.read_text().split("\n")[2].lower() in stage.said("Lead").lower(), "the user never heard")
    stage.notes["title"] = tasks[0]["title"] if tasks else ""


def thread_asks_its_bot(stage):
    """A thread needs what only its bot heard, since the user said it after the work began: it asks its bot and goes on
    with the answer, also where the bot runs one thread at a time."""
    color = stage.word()
    note = stage.folder / "color.txt"
    stage.bot("Lead")
    stage.host.call("updateBot", {"id": stage.bots["Lead"], "maxThreads": 1})
    stage.begins()
    stage.host.send(stage.bots["Lead"], (
        "Hand this to a thread with add_task: run `sleep 60`, then ask you, its bot, which name I gave the new color "
        f"meanwhile, write that name alone into {note}, and report it. It can't know the name before it asks."))
    until(lambda: any(t["status"] == "working" for t in stage.tasks("Lead")), 300, "the work never began")
    stage.tells("Lead", f"The new color's name is {color}. Do nothing with it now: the thread asks you for it.")
    stage.expect(note.exists() and color in note.read_text(), "the thread never got the answer")
    stage.expect(len(stage.tasks("Lead")) == 1, "another task was made for it")


SCENES = [right_one, on_their_page, longer_work, change_midway, asks_a_working_thread, more_once_it_ended,
          thread_asks_its_bot]


def run(args, host, scene, number):
    folder = Path(tempfile.mkdtemp(prefix=f"{scene.__name__}-", dir=host.home))
    stage = Stage(host, Path(args.log), args.backend, args.model, folder, number * len(SCENES) + SCENES.index(scene))
    turns, start = None, time.time()
    try:
        scene(stage)
        turns = stage.turns()
        stage.expect(turns <= LOOP, f"{turns} turns without the user")
    except Exception as error:  # one that couldn't run doesn't stop the others
        stage.failures.append(f"{type(error).__name__}: {error}")
    finally:
        if not args.keep:
            for bot in stage.bots.values():
                try:
                    host.call("deleteBot", {"botId": bot})
                except RuntimeError as error:
                    print(f"couldn't delete a bot: {error}", file=sys.stderr)
            shutil.rmtree(folder)
    return {"scene": scene.__name__, "run": number, "failures": stage.failures, "turns": turns, "notes": stage.notes,
            "seconds": round(time.time() - start)}


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--home", required=True, help="the disposable host's CODYNC_HOME (for its token)")
    p.add_argument("--log", required=True, help="the file that host's output goes to")
    p.add_argument("--port", type=int, default=19555)
    p.add_argument("--backend", default="claude")
    p.add_argument("--model", default="", help="the bots' model (default: the agent's own)")
    p.add_argument("--only", default="", help="comma-separated scenes: " + ", ".join(s.__name__ for s in SCENES))
    p.add_argument("--runs", type=int, default=1, help="how often each scene runs")
    p.add_argument("--jobs", type=int, default=2, help="how many run at once")
    p.add_argument("--keep", action="store_true", help="keep the bots for inspection")
    p.add_argument("--out", default="", help="where the results go (default: <home>/conversations.json)")
    args = p.parse_args()
    wanted = [name for name in args.only.split(",") if name]
    scenes = [s for s in SCENES if not wanted or s.__name__ in wanted]
    host = Host(args.home, args.port)
    with ThreadPoolExecutor(max_workers=args.jobs) as pool:
        plays = [pool.submit(run, args, host, scene, number) for number in range(args.runs) for scene in scenes]
        results = [play.result() for play in plays]
    Path(args.out or host.home / "conversations.json").write_text(json.dumps(results, ensure_ascii=False, indent=1))
    print(f"{'scene':24} {'passed':>7} {'turns':>12}")
    for scene in scenes:
        mine = [r for r in results if r["scene"] == scene.__name__]
        turns = [r["turns"] for r in mine if r["turns"] is not None]
        spread = f"{median(turns):g}, max {max(turns)}" if turns else "-"
        print(f"{scene.__name__:24} {sum(not r['failures'] for r in mine):>4}/{len(mine)} {spread:>12}")
    for r in results:
        if r["failures"]:
            print(f"✗ {r['scene']} {r['run']}: {'; '.join(r['failures'])}")
    return 1 if any(r["failures"] for r in results) else 0


if __name__ == "__main__":
    sys.exit(main())
