"""gen.py HOME MB PAGES DUP: fills a database v2.64.3 made. PAGES pages of two sides, DUP of them a second page of a pair."""
import json, random, sqlite3, sys, uuid
home, mb, pages, dup = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), int(sys.argv[4])
random.seed(7)
c = sqlite3.connect(home + "/codync.db"); c.execute("PRAGMA synchronous=OFF")
assert c.execute("select v from kv where k='schema'").fetchone()[0] == "18"
words = [uuid.uuid4().hex[:random.randint(2, 11)] for _ in range(4000)]
def text(n):
    out, size = [], 0
    while size < n:
        w = random.choice(words); out.append(w); size += len(w) + 1
    return " ".join(out)
pool = [text(30000) for _ in range(40)]
def cut(n):
    s = random.choice(pool); a = random.randint(0, max(0, len(s) - n)); return s[a:a + n]
rev = [int((c.execute("select v from kv where k='rev'").fetchone() or [0])[0])]
def nrev(): rev[0] += 1; return rev[0]
def bot(id, **kw):
    cfg = dict(id=id, name=kw.pop("name", id[:6]), backend="claude", cwd="/tmp", instructions=cut(1500), createdAt=1700000000000, **kw)
    c.execute("insert into bots(id,rev,config,session_id) values(?,?,?,?)", (id, nrev(), json.dumps(cfg), "sid"))
bots = [str(uuid.UUID(int=random.getrandbits(128), version=4)) for _ in range(12)]
for b in bots: bot(b)
threads = ["thread-" + str(uuid.UUID(int=random.getrandbits(128), version=4)) for _ in range(200)]
import time
now = int(time.time() * 1000)
for i, t in enumerate(threads):
    b = bots[i % 12]
    c.execute("insert into parked_threads(id,bot,config,session_id) values(?,?,?,?)", (t, b, json.dumps(dict(id=t, name=t[:12], backend="claude", cwd="/tmp", instructions=cut(1500), createdAt=now, threadOf=b)), "sid"))
    for k in range(8):
        task = f"{i}-{k}"
        c.execute("insert into thread_archive(bot,task,thread,ended_at,data) values(?,?,?,?,?)", (b, task, t, now, json.dumps(dict(id=task, title=cut(40), brief=cut(2500), status="done", thread=t, createdAt=now, endedAt=now, result=cut(2500), setup={"approval": {"mode": "plan"}}))))
def add(chat, kind, turn, data, id=None):
    id = id or str(uuid.UUID(int=random.getrandbits(128), version=4))
    c.execute("insert into entries(id,bot_id,rev,kind,turn,data,created_at,updated_at) values(?,?,?,?,?,?,?,?)",
              (id, chat, nrev(), kind, turn, json.dumps(data), 1700000000000 + rev[0], 1700000000000 + rev[0]))
    return id
sides = bots + threads
import itertools
pairs = (list(itertools.combinations(bots, 2)) + list(itertools.product(bots, threads)))[:pages - dup]
seen = {}
for i, (a, b) in enumerate(pairs + pairs[:dup]):
    page = str(uuid.UUID(int=random.getrandbits(128), version=4)); again = i >= len(pairs)
    talk = {"floor": "auto"} if again else {}
    bot(page, kind="group", members=[a, b], conversation=talk)
    for m in (a, b):
        bot(f"groupchat-{page}.{m}", threadOf=m)
    for t in range(1, 9):
        rid = str(uuid.UUID(int=random.getrandbits(128), version=4))
        caps = [add(h, "notice", t, {"text": "", "conversation": {"id": page, "name": "x", "status": "completed", "lead": "asked"}, "conversationAnchor": rid}) for h in (a, b)]
        add(page, "agent", t, {"text": cut(600), "final": True, "author": a, "request": {"id": rid + "r", "from": a, "to": b, "status": "completed", "links": caps, "level": "auto" if again else None}}, rid)
        add(page, "agent", t, {"text": cut(1500), "final": True, "author": b})
c.commit()
size = lambda: c.execute("pragma page_count").fetchone()[0] * 4096 / 1e6
turn = 0
while size() < mb:
    for _ in range(200):
        turn += 1; chat = random.choice(sides)
        add(chat, "user", turn, {"text": cut(300)})
        for _ in range(12):
            n = min(28000, int(random.expovariate(1 / 3300)) + 200)
            add(chat, "tool", turn, {"title": "Bash", "status": "completed", "input": {"command": cut(200)}, "output": cut(n)})
        add(chat, "agent", turn, {"text": cut(1200), "final": True, "author": chat})
    c.commit()
c.execute("insert into kv(k,v) values('rev',?) on conflict(k) do update set v=excluded.v", (str(rev[0]),))
c.commit(); c.execute("pragma wal_checkpoint(truncate)")
print(size(), c.execute("select count(*) from entries").fetchone(), c.execute("select count(*) from bots").fetchone())
