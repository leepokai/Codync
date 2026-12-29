import assert from "node:assert/strict";
import test from "node:test";
import { turnOf } from "./model.mjs";
import { SCENARIOS } from "./scenarios.mjs";

test("a title quoting the first message cannot replace the agent's opening", () => {
  const scenario = SCENARIOS.find((s) => s.name === "warm-patch");
  const first = "CODYNC-WARM-PATCH-BEFORE: hello";
  const title = { messages: [{ role: "user", content: `Here is the first message of the conversation:\n\n<message>\n${first}\n</message>\n\nReply with only the title.` }] };
  const chat = (content) => ({ messages: [{ role: "system", content: "original" }, { role: "user", content }], tools: [{ function: { name: "execute" } }] });
  const answer = (request) => {
    const turn = turnOf(request);
    return turn.mark ? scenario.model(request, turn).content : "ok";
  };
  assert.equal(answer(chat(first)), "ok");
  assert.equal(answer(title), "ok");
  const next = chat('<warm_patch kind="profile">UPSTREAM-PROFILE-WORD</warm_patch> CODYNC-WARM-PATCH-AFTER');
  assert.equal(answer(next), "patched");
  assert.equal(answer({ ...next, tools: [] }), "the opening changed");
  assert.equal(turnOf({ ...title, tools: next.tools }).mark, "CODYNC-WARM-PATCH-BEFORE");
});
