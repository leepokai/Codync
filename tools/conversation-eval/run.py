#!/usr/bin/env python3
"""How bots on real agents talk to each other: short scenes on a real host, checked against what the host kept.

A scene (scenes.py) makes bots of its own, says what a user would, waits until none of them works any more, and looks at
who was asked, what came back and how many turns that took (stage.py).

Run it on a disposable host whose output goes to a file, never on yours (it creates and deletes bots):
    CODYNC_HOME=/tmp/eval-home host/target/debug/codync-host serve --port 19555 > /tmp/eval-host.log
    tools/conversation-eval/run.py --home /tmp/eval-home --log /tmp/eval-host.log [--backend codex] [--runs 5]
Each run is kept as it ends: started again with the same --out, it plays those that are missing.
"""
import argparse
import json
import shutil
import sys
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from statistics import median

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent)]
from eval_host import Host  # noqa: E402
from scenes import SCENES  # noqa: E402
from stage import Stage  # noqa: E402

KEEPS = threading.Lock()


def run(args, host, scene, number):
    folder = Path(tempfile.mkdtemp(prefix=f"{scene.__name__}-", dir=host.home))
    agent = {"backend": args.backend, **({"model": args.model} if args.model else {})}
    stage = Stage(host, Path(args.log), agent, folder, number * len(SCENES) + SCENES.index(scene), number)
    turns, tokens, start, broke = None, None, time.time(), []
    try:
        try:
            scene(stage)
        except RuntimeError:
            raise
        except Exception as error:  # an agent that never ends, or didn't do what the scene goes on with, failed it
            stage.failures.append(f"{type(error).__name__}: {error}")
            broke = [] if stage.from_ms else ["it never began"]
        turns = stage.turns()
        stage.expect(turns <= stage.loop, f"{turns} turns without the user")
        stage.notes["strays"] = stage.strays()
        tokens = stage.tokens()
        broke += stage.broke()
    except RuntimeError as error:  # the host, which says nothing about the agents; the other runs go on
        broke.append(str(error))
    finally:
        if not args.keep:
            for bot in [*stage.groups, *stage.bots.values()]:
                try:
                    host.call("deleteBot", {"botId": bot})
                except RuntimeError as error:
                    print(f"couldn't delete a bot: {error}", file=sys.stderr)
            shutil.rmtree(folder)
    return {"scene": scene.__name__, "run": number, "backend": args.backend, "model": args.model,
            "failures": stage.failures, "broke": broke, "turns": turns, "tokens": tokens, "notes": stage.notes, "seconds": round(time.time() - start)}


def others(host):
    """The bots on the host that no scene of this run made, by name: all but its lead."""
    return [bot["name"] for bot in host.snapshot().values()
            if bot.get("kind") == "agent" and not bot.get("lead") and not bot.get("deleted")]


def same_agent(results, args):
    """Those of `results` that were played by the agent and model this run plays: one --out can hold several."""
    return [r for r in results if (r["backend"], r["model"]) == (args.backend, args.model)]


def report(scenes, played):
    results = [r for r in played if not r["broke"]]
    print(f"{'scene':24} {'passed':>7} {'turns':>12} {'read, as plain input':>21}")
    for scene in scenes:
        mine = [r for r in results if r["scene"] == scene.__name__]
        turns = [r["turns"] for r in mine if r["turns"] is not None]
        spread = f"{median(turns):g}, max {max(turns)}" if turns else "-"
        read = [cached * 0.05 + written * 2 + plain for cached, written, plain in (r["tokens"] for r in mine if r["tokens"])]
        cost = f"{median(read):,.0f}" if read else "-"
        print(f"{scene.__name__:24} {sum(not r['failures'] for r in mine):>4}/{len(mine)} {spread:>12} {cost:>21}")
    for r in sorted(results, key=lambda r: (r["scene"], r["run"])):
        if r["failures"]:
            print(f"✗ {r['scene']} {r['run']}: {'; '.join(r['failures'])}")
    for r in played:
        if r["broke"]:
            print(f"- {r['scene']} {r['run']} broke and counts as neither: {'; '.join(r['broke'])}")
    print(f"named another with a bare @: {sum(bool(r['notes'].get('strays')) for r in results)} of {len(results)}")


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
    p.add_argument("--out", default="", help="where the results go (default: <home>/conversations-<backend>.json)")
    args = p.parse_args()
    wanted = [name for name in args.only.split(",") if name]
    scenes = [s for s in SCENES if not wanted or s.__name__ in wanted]
    host = Host(args.home, args.port)
    left = others(host)
    if left:
        return f"The host has bots of its own ({', '.join(left[:5])}), which the scenes' bots would ask too: use a new home, and --out for the runs there are."
    out = Path(args.out or host.home / f"conversations-{args.backend}.json")
    # One that broke off is played again.
    results = [r for r in json.loads(out.read_text()) if not r["broke"]] if out.exists() else []
    had = {(r["scene"], r["run"]) for r in same_agent(results, args)}

    def play(scene, number):
        result = run(args, host, scene, number)
        with KEEPS:
            results.append(result)
            out.write_text(json.dumps(results, ensure_ascii=False, indent=1))
            ended = "; ".join(f"broke: {why}" for why in result["broke"]) or "; ".join(result["failures"]) or "ok"
            print(time.strftime("%H:%M:%S"), scene.__name__, number, ended, flush=True)

    with ThreadPoolExecutor(max_workers=args.jobs) as pool:
        plays = [pool.submit(play, scene, number) for number in range(args.runs) for scene in scenes
                 if (scene.__name__, number) not in had]
        for done in plays:
            done.result()
    shown = [r for r in same_agent(results, args) if r["scene"] in {s.__name__ for s in scenes}]
    report(scenes, shown)
    return 1 if any(r["failures"] or r["broke"] for r in shown) else 0


if __name__ == "__main__":
    sys.exit(main())
