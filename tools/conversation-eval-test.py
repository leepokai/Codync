#!/usr/bin/env python3
"""tools/conversation-eval: what a run that ended badly counts as."""
import sys
import tempfile
import types
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent / "conversation-eval"))
import run as player  # noqa: E402
from eval_host import StillWaiting  # noqa: E402


class FakeHost:
    def __init__(self, home, notice=None):
        self.home, self.notice = Path(home), notice

    def call(self, method, _body):
        return {"bot": {"id": "lead"}} if method == "createBot" else {}

    def settle(self, _bots):
        pass

    def snapshot(self):
        return {"lead": {"id": "lead"}}

    def history(self, _chat):
        return [{"kind": "notice", "createdAt": 0, "data": self.notice}] if self.notice else []

    def finals(self, _chat):
        return []


def played(does, notice=None, begins=True):
    def scene(stage):
        stage.bot("Lead")
        if begins:
            stage.begins()
        does(stage)

    player.SCENES.append(scene)
    with tempfile.TemporaryDirectory() as home:
        log = Path(home) / "log"
        log.touch()
        args = types.SimpleNamespace(backend="codex", model="", log=str(log), keep=False)
        try:
            return player.run(args, FakeHost(home, notice), scene, 0)
        finally:
            player.SCENES.remove(scene)


def raises(error):
    def does(_stage):
        raise error
    return does


class Outcomes(unittest.TestCase):
    def test_agents_that_never_end_failed_the_scene_and_their_turns_count(self):
        result = played(raises(StillWaiting("still at work")))
        self.assertEqual((result["broke"], result["turns"]), ([], 0))
        self.assertIn("still at work", result["failures"][0])

    def test_a_bot_that_hands_out_no_task_failed_the_scene(self):
        result = played(lambda stage: stage.task("Lead"))
        self.assertFalse(result["broke"])
        self.assertIn("handed out no task", result["failures"][0])

    def test_a_host_that_cant_be_asked_says_nothing_about_the_agents(self):
        self.assertTrue(played(raises(RuntimeError("history: gone")))["broke"])

    def test_a_turn_the_host_says_failed_says_nothing_about_them_either(self):
        out = {"style": "error", "text": "The agent failed: out of usage"}
        self.assertEqual(played(raises(StillWaiting("still at work")), out)["broke"], [out["text"]])

    def test_a_scene_whose_bots_were_never_ready_broke(self):
        self.assertTrue(played(raises(StillWaiting("no reply")), begins=False)["broke"])

    def test_only_bots_the_user_could_still_reach_stand_in_the_way(self):
        rows = [{"name": "Codync", "kind": "agent", "lead": True}, {"name": "Lead0", "kind": "agent", "deleted": True},
                {"name": "Friends3", "kind": "group"}, {"name": "Ledger0", "kind": "agent"}]
        host = types.SimpleNamespace(snapshot=lambda: dict(enumerate(rows)))
        self.assertEqual(player.others(host), ["Ledger0"])

    def test_another_agents_runs_in_the_same_file_arent_this_ones(self):
        runs = [{"backend": backend, "model": model} for backend in ("claude", "codex") for model in ("", "small")]
        self.assertEqual(player.same_agent(runs, types.SimpleNamespace(backend="codex", model="")), [runs[2]])


if __name__ == "__main__":
    unittest.main()
