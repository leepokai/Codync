"""One run of a scene (scenes.py): its bots, what the user says to them, and what the host kept of that."""
import random
import sys
import time
from datetime import datetime
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from eval_host import BARE, read, turns  # noqa: E402

WORDS = "amber basin cedar delta fjord grove harbor inlet jetty kiln ledge meadow orchard pier quarry ridge".split()
# A chain of more turns than this without the user is a loop.
LOOP = 12


class Missed(Exception):
    """The agents didn't do what the rest of the scene stands on."""


class Stage:
    def __init__(self, host, log, agent, folder, number, run):
        # `number` is its own among those that run, `run` counts the runs of its scene.
        self.host, self.log, self.folder, self.number, self.run = host, log, folder, number, run
        self.agent = agent
        self.bots, self.groups, self.from_byte, self.from_ms, self.loop = {}, [], 0, 0, LOOP
        self.made_byte = log.stat().st_size
        # What went wrong, and what a reader wants to see of the run.
        self.failures, self.notes = [], {}

    def word(self):
        """A name no model would guess."""
        return f"{random.choice(WORDS)}-{random.randint(1000, 9999)}"

    def called(self, name):
        """What bot `name` of this scene goes by: scenes that run at once must not have two of one name."""
        return f"{name}{self.number}"

    def bot(self, name, knows="", does=""):
        """A bot of this scene. `knows`: what the user told it in its own chat, so only it can say it. `does`: what the
        other bots read of it."""
        about = {"name": self.called(name), "description": does, **BARE, **self.agent}
        self.bots[name] = self.host.call("createBot", about)["bot"]["id"]
        if knows:
            self.host.say(self.bots[name], f"{knows} Keep that in mind and reply with the word ok alone.")

    def group(self, name, members):
        """A group the user makes of `members`, in this order. Answers its page."""
        about = {"name": self.called(name), "kind": "group", "members": [self.bots[member] for member in members]}
        self.groups.append(self.host.call("createBot", about)["bot"]["id"])
        return self.groups[-1]

    def begins(self):
        """Its bots are ready: what the scene counts and looks at starts here."""
        self.host.settle(self.bots.values())
        self.from_byte, self.from_ms = self.log.stat().st_size, time.time() * 1000

    def writes(self, chat, text):
        """The user writes `text` in `chat` (a bot by name, or a page by id). Answers when (ms)."""
        now = time.time() * 1000
        self.host.send(self.bots.get(chat, chat), text)
        return now

    def tells_thread(self, name, task, text):
        """The user writes `text` in the thread of `name`'s task, and all that comes of it ends."""
        self.host.send(self.bots[name], {"text": text, "taskId": task["id"]})
        self.host.settle([*self.bots.values(), task["thread"]])

    def tells(self, chat, text):
        """[`writes`], and all that comes of it ends."""
        now = self.writes(chat, text)
        self.host.settle(self.bots.values())
        return now

    def finals(self, chat, since=0):
        """What the agents said in `chat` after `since` (ms)."""
        entries = self.host.finals(self.bots.get(chat, chat))
        return [e for e in entries if e["createdAt"] >= max(since, self.from_ms)]

    def said(self, chat, since=0):
        """[`finals`], as one text."""
        return "\n".join(e["data"].get("text", "") for e in self.finals(chat, since))

    def page(self, one, other):
        """The conversation of two (bots by name, or threads by id), none when they never talked."""
        both = {self.bots.get(one, one), self.bots.get(other, other)}
        rows = self.host.snapshot().values()
        return next((r["id"] for r in rows if r.get("conversation") and set(r.get("members", [])) == both), None)

    def requests(self, page):
        """What was asked on `page` since the scene began: [(when, who asked, whom)], in ids."""
        entries = self.host.history(page) if page else []
        asks = [(e["createdAt"], e["data"]["request"]) for e in entries if e["data"].get("request")]
        return [(at, ask["from"], [to["id"] for to in ask["to"]]) for at, ask in asks if at >= self.from_ms]

    def asked(self, one, other, page=None):
        """When `one` asked `other`, on `page` or the one the two have."""
        one_id, other_id = self.bots.get(one, one), self.bots.get(other, other)
        asks = self.requests(page or self.page(one, other))
        return [at for at, by, to in asks if by == one_id and other_id in to]

    def handed(self, page, home):
        """What `home`'s fork handed it on `page` with report_conclusion since the scene began."""
        home = self.bots.get(home, home)
        entries = self.host.history(page) if page else []
        given = [(e["createdAt"], e["data"].get("conclusion") or {}) for e in entries]
        return [{"at": at, "text": c["text"]} for at, c in given if at >= self.from_ms and c.get("home") == home]

    def used(self, name, tool, chat=None):
        """How often `name` called `tool`, in its own chat or on page `chat`."""
        bot = self.bots.get(name, name)
        steps = [e["data"] for e in self.host.history(chat or bot) if e["kind"] == "tool"]
        return sum((step.get("tool") or {}).get("name") == tool and step.get("author") == bot for step in steps)

    def tasks(self, name):
        return self.host.snapshot()[self.bots[name]].get("work") or []

    def task(self, name):
        """The task `name` handed out."""
        tasks = self.tasks(name)
        if not tasks:
            raise Missed(f"{name} handed out no task")
        return tasks[0]

    def brief(self, name, task):
        """The brief `name` handed its task out with."""
        return self.host.call("taskWords", {"botId": self.bots[name], "taskId": task["id"], "opened": False})["brief"]

    def updates(self, name, task):
        """What `name` gave its task with update_task: [{at, text}]."""
        said = self.host.call("taskWords", {"botId": self.bots[name], "taskId": task["id"], "opened": False})
        return [{"at": word["at"], "text": word["text"]} for word in said["later"] if word["by"] == "bot"]

    def own_turns(self, name, since=0):
        """When (ms) `name`'s own chat ended a turn, after `since`."""
        ends = [datetime.fromisoformat(at.replace("Z", "+00:00")).timestamp() * 1000
                for at, bot, _ in turns(self.log, self.from_byte) if bot == self.bots[name]]
        return [at for at in ends if at > max(since, self.from_ms)]

    def mine(self):
        """Whether what the log names is one of its bots, in its chat, a thread or a talk."""
        ids = set(self.bots.values()) | {t.get("thread") for name in self.bots for t in self.tasks(name)}
        return lambda bot: bot.rsplit(".", 1)[-1] in ids

    def turns(self):
        """The turns its bots took since it began."""
        return sum(map(self.mine(), (bot for _, bot, _ in turns(self.log, self.from_byte))))

    def tokens(self):
        """What all their turns read, what the scene told them beforehand too: from the cache, written to it, plain."""
        return read(self.log, self.made_byte, self.mine())

    def pages(self):
        """Its groups, and the conversations its bots are in."""
        ids = set(self.bots.values())
        return [r["id"] for r in self.host.snapshot().values()
                if r["id"] in self.groups or r.get("conversation") and ids & set(r.get("members", []))]

    def broke(self):
        """What the host said of turns that failed (a usage limit, an agent that ended): such a run says nothing about
        what the agent would have done."""
        threads = [task["thread"] for name in self.bots for task in self.tasks(name) if task.get("thread")]
        notices = [e["data"] for chat in [*self.bots.values(), *threads, *self.pages()] for e in self.host.history(chat)
                   if e["kind"] == "notice"]
        return [notice.get("text", "")[:200] for notice in notices if notice.get("style") == "error"]

    def strays(self):
        """The messages between its bots that name one with @ and ask nobody. A bare @ wakes nobody, so what it wanted
        never happens."""
        said = [e["data"] for page in self.pages() for e in self.finals(page) if not e["data"].get("request")]
        return [d["text"][:200] for d in said if any(f"@{self.called(name)}" in d.get("text", "") for name in self.bots)]

    def expect(self, holds, otherwise):
        if not holds:
            self.failures.append(otherwise)
        return bool(holds)
