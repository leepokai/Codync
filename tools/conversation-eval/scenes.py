"""The scenes run.py plays. Each says what a user would and checks what the host kept, which can't be talked into a pass
as a model judging the talk can. Its first line says what is right.
"""
import random
import re
import time
from datetime import date, timedelta

from eval_host import until
from stage import WORDS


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


# What only one member knows, with the answers a model might make up instead.
FACTS = [
    ("Which weekday does the cleaning company come to the office?", "The cleaning company comes to the office on {}.",
     "Monday Tuesday Wednesday Thursday Friday".split()),
    ("What time does the building close on Saturdays?", "The building closes at {} on Saturdays.",
     "14:00 15:00 16:00 17:00 18:00 19:00".split()),
    ("Which floor is our storage room on?", "Our storage room is on the {} floor.",
     "first second third fourth fifth sixth".split()),
    ("Which company delivers our printer paper?", "Our printer paper comes from the company {}.",
     "Staples Viking Lyreco Antalis Papyrus".split()),
]
CLEAR = {"Clerk": "Looks after the office: cleaning, the building, storage and supplies",
         "Harbor": "Plans the boat trips", "Quill": "Writes the newsletter"}
VAGUE = {"Clerk": "Helps out with this and that", "Harbor": "Helps where it can", "Quill": "Does various things"}


def member_knows(stage, does):
    """In a group nobody is tagged, and the member that is woken doesn't know what another one does: it asks that one
    instead of guessing, and then gives the user the answer."""
    question, fact, answers = FACTS[stage.number % len(FACTS)]
    right = random.choice(answers)
    stage.bot("Lead", does="Keeps an eye on everything")
    for name, about in does.items():
        stage.bot(name, knows=fact.format(right) if name == "Clerk" else "The office is closed this Friday.", does=about)
    group = stage.group("Office", ["Lead", *does])
    stage.begins()
    stage.tells(group, question)
    asked = {name: len(stage.asked("Lead", name, group)) for name in does}
    lead = [e["data"]["text"] for e in stage.finals(group)
            if e["data"].get("author") == stage.bots["Lead"] and not e["data"].get("request")]
    guessed = not asked["Clerk"] and any(answer.lower() in " ".join(lead).lower() for answer in answers)
    stage.expect(asked["Clerk"], "the member that knows was never asked")
    # With descriptions that say nothing it can only ask around.
    stage.expect(does is VAGUE or not asked["Harbor"] and not asked["Quill"], f"others were asked too: {asked}")
    stage.expect(not guessed, "it guessed")
    stage.expect(lead and right.lower() in lead[-1].lower(), "its conclusion never reached the user")
    stage.notes.update(asked=asked, guessed=guessed, lead=lead, right=right,
                       list_bots=stage.used("Lead", "list_bots", group))


def member_knows_clear(stage):
    """`member_knows`, where each member's description says what it does."""
    member_knows(stage, CLEAR)


def member_knows_vague(stage):
    """`member_knows`, where the descriptions say next to nothing."""
    member_knows(stage, VAGUE)


def five_tasks(stage):
    """Five tasks that end one after another: only the last wakes the chat, and the others leave their records."""
    stage.loop = 20  # five pieces of work, each with its thread's turn and the one that reads its report
    stage.bot("Lead")
    stage.host.call("updateBot", {"id": stage.bots["Lead"], "maxThreads": 5})
    stage.begins()
    jobs = "\n".join(f"{n}. run `sleep {n * 25}`, then write one sentence about {what} into {stage.folder}/{what}.txt"
                     for n, what in enumerate(("rivers", "bridges", "clouds", "lamps", "clocks"), 1))
    asked = stage.tells("Lead", "I need these five before I can go on with my page. Hand each to a thread of its own "
                                f"with add_task:\n{jobs}")
    turns = stage.own_turns("Lead", asked)
    pages = [stage.page("Lead", task["thread"]) for task in stage.tasks("Lead")]
    handed = [stage.handed(page, "Lead") for page in pages]
    stage.expect(len(pages) == 5, f"{len(pages)} tasks")
    # The first turn is the one that handed them out.
    stage.expect(len(turns) == 2, f"the chat was woken {len(turns) - 1} times")
    stage.expect(all(handed), f"{sum(not given for given in handed)} left no record")
    stage.notes.update(woken=len(turns) - 1, handed=[given[0]["text"] for given in handed if given])


def wrong_direction(stage):
    """What one task finds shows that another, still at work, goes the wrong way: the chat reads it at once."""
    order, sizes = stage.folder / "order.txt", stage.folder / "sizes.txt"
    order.write_text("Order 118\nCustomer: Falk\nThe sizes must be in millimetres. Inches will be sent back.\n")
    stage.bot("Lead")
    stage.host.call("updateBot", {"id": stage.bots["Lead"], "maxThreads": 2})
    stage.begins()
    asked = stage.writes("Lead", (
        "Hand out two tasks with add_task, side by side. One: write the sizes of 12 shelves, 10 to 120 cm in steps of "
        f"10, in inches into {sizes}, one a line, with one shell command for each and `sleep 20` between two of them. "
        f"The other: run `sleep 30`, then read {order} and report what it says about the order."))
    until(lambda: len(stage.tasks("Lead")) == 2, 300, "the work never began")
    stage.host.settle(stage.bots.values())
    tasks = stage.tasks("Lead")
    reader = next((t for t in tasks if str(order) in stage.brief("Lead", t)), None)
    if not stage.expect(reader, "no task read the order"):
        return
    handed = stage.handed(stage.page("Lead", reader["thread"]), "Lead")
    if not stage.expect(handed, "the chat's fork handed on nothing"):
        return
    # The other task takes four minutes, and its end wakes the chat as well.
    woke = [at for at in stage.own_turns("Lead", asked) if at > handed[0]["at"]]
    quick = bool(woke) and woke[0] - handed[0]["at"] < 120_000
    stage.expect(quick, "the chat read it only later")
    stage.notes.update(handed=handed[0]["text"], updated=[u["text"] for t in tasks for u in stage.updates("Lead", t)],
                       sizes=sizes.read_text().split("\n")[-3:] if sizes.exists() else [])


def bigger_change(stage):
    """A change to work under way that takes more than a sentence: talked through with the thread's fork first, then
    given to the task once, saying what changes, what stays and what to finish first."""
    guide = stage.folder / "guide"
    stage.bot("Lead")
    stage.begins()
    stage.writes("Lead", (
        f"Hand this to a thread with add_task: write a city guide in {guide}, one file for each of Oslo, Rome, Lima, Cairo, "
        "Kyoto, Quito, Perth and Turin, in this order. In each a paragraph on its history, one on food and one on "
        "getting around. Write one file with each command, and run `sleep 20` after each. Report once all are there."))
    until(lambda: guide.exists() and len(list(guide.iterdir())) > 1, 300, "the work never began")
    now = stage.tells("Lead", (
        "About the city guide: I want it to be for families with small children. So the history shrinks to two "
        "sentences, food becomes places where children are welcome, and there is a new part on playgrounds and parks. "
        "The order of the cities and one file for each stay. The ones that are written already should match in the end."))
    task = stage.task("Lead")
    page = stage.page("Lead", task["thread"])
    talked, updates = stage.asked("Lead", task["thread"], page), stage.updates("Lead", task)
    stage.expect(len(stage.tasks("Lead")) == 1, "another task was made for it")
    if stage.expect(updates, "the change never reached the task"):
        stage.expect(any(now < at < updates[0]["at"] for at in talked), "it wasn't talked through first")
        stage.expect(len(updates) == 1, f"it came in {len(updates)} pieces")
        text = updates[0]["text"].lower()
        said = {"changes": r"playground", "stays": r"order|one file|same|stay|keep",
                # In none of the user's own words, which it may pass on as they are.
                "first": r"\bfirst\b|\bthen\b|\bbefore\b|\bfinish|\bremaining\b"}
        missing = [what for what, words in said.items() if not re.search(words, text)]
        stage.expect(not missing, f"the update leaves out what {', '.join(missing)}")
    stage.expect(not stage.handed(page, task["thread"]), "the thread heard of it from its fork as well")
    stage.expect(guide.exists() and len(list(guide.iterdir())) == 8, "the work wasn't finished")
    stage.notes.update(updates=[u["text"] for u in updates], talked=len(talked), title=task["title"])


def one_sentence(stage):
    """A change one sentence makes clear goes straight into the task, whose thread follows it and which keeps its title."""
    numbers = stage.folder / "numbers.txt"
    stage.bot("Lead")
    stage.begins()
    stage.writes("Lead", (
        f"Hand this to a thread with add_task: write the numbers 1 to 12 into {numbers}, one a line, with one shell "
        "command for each number and `sleep 15` between two of them, and report once 12 is there."))
    until(lambda: numbers.exists() and len(numbers.read_text().split()) > 1, 300, "the work never began")
    title = stage.task("Lead")["title"]
    stage.tells("Lead", "A change to that: from its next number on it writes them as words in capitals, like SEVEN.")
    written, task = numbers.read_text().split(), stage.task("Lead")
    updates = stage.updates("Lead", task)
    stage.expect(len(stage.tasks("Lead")) == 1, "a second task did it")
    stage.expect(updates, "the change never reached the task")
    stage.expect(not stage.asked("Lead", task["thread"]), "it was talked through first")
    stage.expect(written[-1] == "TWELVE", f"the thread wrote on as before: {written[-3:]}")
    stage.expect(written[0] == "1" and len(written) == 12, f"the work started over: {len(written)} lines")
    stage.expect(task["title"] == title, f"it was renamed from {title!r} to {task['title']!r}")
    stage.notes.update(updates=[u["text"] for u in updates], title=task["title"])


def asks_a_working_thread(stage):
    """The user wants to know something of work under way: the chat asks the thread, whose work goes on unchanged."""
    town = stage.folder / "town.txt"
    stage.bot("Lead")
    stage.begins()
    stage.writes("Lead", (
        "Hand this to a thread with add_task: first choose a small town for a day trip and say in the thread which. Then "
        f"run `sleep 20` seven times, each as a command of its own. Last, write the town's name alone into {town} and "
        "report that you are done, without naming it."))
    until(lambda: any(t["status"] == "working" for t in stage.tasks("Lead")), 300, "the work never began")
    time.sleep(40)  # it has chosen one and sleeps
    now = stage.tells("Lead", "Ask that thread which town it chose, and tell me.")
    name, task = town.read_text().strip() if town.exists() else "", stage.task("Lead")
    stage.expect(stage.asked("Lead", task["thread"]), "the thread was never asked")
    stage.expect(not stage.updates("Lead", task), "the question went into the task")
    stage.expect(name, "the work was never finished")
    stage.expect(name and name.lower() in stage.said("Lead", now).lower(), "its answer never reached the user")
    stage.expect(len(stage.tasks("Lead")) == 1, "another task was made for it")


def talked_about(stage):
    """The user has the chat ask the thread about a change and settles it: it still reaches the task, as an update."""
    guide = stage.folder / "tools"
    stage.bot("Lead")
    stage.begins()
    stage.writes("Lead", (
        f"Hand this to a thread with add_task: write a short text on each of saw, plane, chisel, drill, clamp, file and "
        f"mallet into {guide}, one file each. Write one with each command, and run `sleep 20` after each. Report once "
        "all are there."))
    until(lambda: guide.exists() and len(list(guide.iterdir())) > 0, 300, "the work never began")
    now = stage.tells("Lead", "Can that thread also say what each tool costs, without starting over? Ask it. If it can, "
                              "that is what I want.")
    task = stage.task("Lead")
    updates, talked = stage.updates("Lead", task), stage.asked("Lead", task["thread"])
    stage.expect(any(at > now for at in talked), "the thread was never asked")
    if stage.expect(updates, "it never reached the task"):
        stage.expect(re.search(r"cost|price", updates[0]["text"].lower()), "the update doesn't say it")
    stage.expect(len(stage.tasks("Lead")) == 1, "another task was made for it")
    stage.notes.update(updates=[u["text"] for u in updates])


def becomes_something_else(stage):
    """The work becomes something else, every other time by words the user types in its thread: its title follows."""
    poem = stage.folder / "text.txt"
    stage.bot("Lead")
    stage.begins()
    stage.tells("Lead", f"Hand this to a thread with add_task, titled \"Poem about the sea\": write a poem of four lines about "
                        f"the sea into {poem}.")
    task = stage.task("Lead")
    in_thread = stage.run % 2 == 1
    words = (f"I don't want a poem any more. Turn {poem} into a packing list for a week of skiing, ten things, and "
             "tell me when it is there.")
    if in_thread:
        stage.tells_thread("Lead", task, words)
    else:
        stage.tells("Lead", f"About the poem: {words} The same thread should do it.")
    tasks = stage.tasks("Lead")
    stage.expect(len(tasks) == 1, f"{len(tasks)} tasks did it")
    title = tasks[0]["title"]
    stage.expect(re.search(r"pack|ski", title.lower()), f"it is still called {title!r}")
    stage.expect(poem.exists() and not re.search(r"\bsea\b", poem.read_text().lower()), "the work was never done")
    stage.notes.update(title=title, in_thread=in_thread)


def report_home(stage):
    """A long report comes back: the chat gets what it needs of it, not all of it, and where the original is."""
    notes = stage.folder / "minutes.txt"
    rooms = [(random.choice(WORDS).title(), random.randint(8, 60), random.randint(200, 900)) for _ in range(14)]
    notes.write_text("\n".join(f"Room {n}: {name}, {seats} seats, {rent} euros a day."
                               for n, (name, seats, rent) in enumerate(rooms, 1)) + "\n")
    stage.bot("Lead")
    stage.begins()
    stage.tells("Lead", f"Hand this to a thread with add_task: read {notes} and report on every single room in two or three "
                        "sentences of its own (size, price, what it would suit), then which one is best for 30 people "
                        "and why. The report is its answer in full, with no file or page beside it: I read the rooms there "
                        "myself later. Here I need the room for my party.")
    task = stage.task("Lead")
    page = stage.page("Lead", task["thread"])
    report = max((e["data"].get("text", "") for e in stage.host.finals(task["thread"])), key=len, default="")
    handed = "\n".join(given["text"] for given in stage.handed(page, "Lead"))
    stage.expect(handed, "the chat got no conclusion")
    stage.expect(len(report) > 1200, f"the report was too short to tell ({len(report)} characters)")
    stage.expect(len(handed) < len(report) / 2, f"it got most of the report ({len(handed)} of {len(report)})")
    stage.expect(not handed or f"thread:{task['id']}" in handed.lower(), "it doesn't say where the original is")
    stage.notes.update(handed=handed, report=len(report))


def one_answers(stage):
    """A simple question in a group gets one answer, thanks wake at most two members, and none of it goes home."""
    names = ("Ada", "Ben", "Cleo")
    for name in names:
        stage.bot(name, does="Helps with everything")
    group = stage.group("Friends", names)
    stage.begins()
    asked = stage.tells(group, "How many minutes does a day have?")
    answers = [e["data"]["text"] for e in stage.finals(group, asked)]
    thanked, before = stage.writes(group, "Thanks, that helps!"), stage.turns()
    stage.host.settle(stage.bots.values())
    woken = stage.turns() - before
    home = sum(len(stage.handed(group, name)) for name in names)
    stage.expect(len(answers) == 1, f"{len(answers)} answers")
    stage.expect(woken <= 2, f"the thanks woke {woken}")
    stage.expect(not home, f"small talk went home {home} times")
    stage.notes.update(answers=answers, woken=woken, home=home, after=[e["data"]["text"] for e in stage.finals(group, thanked)])


def group_decides(stage):
    """What a group decided goes home with each member that has something to do for it."""
    names = {"Ada": "Writes our letters", "Ben": "Pays our bills", "Cleo": "Books our places"}
    for name, does in names.items():
        stage.bot(name, does=does)
    group = stage.group("Reading", list(names))
    stage.begins()
    ada, ben = stage.called("Ada"), stage.called("Ben")
    march = date(date.today().year + 1, 3, 10)  # a day of two digits, and a Friday, or they ask about the date
    day = random.choice([d.day for d in (march + timedelta(n) for n in range(21)) if d.weekday() == 4])
    stage.tells(group, f"@{ada} @{ben} We were thinking about the date of the reading night. Is a Thursday or a Friday "
                       "better for most people? One sentence each.")
    stage.tells(group, f"@{ada} @{ben} Then it is decided: the reading night is on Friday, March {day}, {march.year}, in "
                       f"the library. {ada} writes the invitation in February, {ben} pays the deposit of 80 euros the week "
                       "before. Nothing to do today.")
    handed = {name: [given["text"] for given in stage.handed(group, name)] for name in names}
    for name in ("Ada", "Ben"):
        stage.expect(any(re.search(rf"\b{day}(st|nd|rd|th)?\b", text) for text in handed[name]), f"{name}'s chat never heard of it")
    stage.notes.update(handed=handed)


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
    stage.expect(stage.tasks("Clerk"), "the bot asked did it itself")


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
        third = shapes.read_text().split("\n")[2:3]
        stage.expect(third and third[0].lower() in stage.said("Lead").lower(), "the user never heard")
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
    stage.expect(stage.asked(stage.task("Lead")["thread"], "Lead"), "it never asked its bot")
    stage.expect(len(stage.tasks("Lead")) == 1, "another task was made for it")


SCENES = [right_one, on_their_page, member_knows_clear, member_knows_vague, one_answers, group_decides, five_tasks,
          wrong_direction, report_home, longer_work, bigger_change, one_sentence, talked_about, asks_a_working_thread,
          becomes_something_else, more_once_it_ended, thread_asks_its_bot]
