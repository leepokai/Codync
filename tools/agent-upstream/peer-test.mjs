// node --test tools/agent-upstream/peer-test.mjs
import assert from "node:assert/strict";
import test from "node:test";
import { SCENARIOS } from "./scenarios.mjs";

test("the peer scenario addresses the newest session even when names collide", () => {
  const peer = SCENARIOS.find((scenario) => scenario.name === "peer");
  const tools = ["ListAgents", "SendMessage"].map((name) => ({ function: { name } }));
  const content = "Peer sessions (2):\n  workspace-68 [c82633] · started 30s ago\n  workspace-68 [b94e3a] · started 0s ago";
  const reply = peer.model({ tools }, { mark: "peer", after: [{ role: "tool", content }] });
  assert.equal(JSON.parse(reply.toolCalls[0].arguments).to, "workspace-68 [b94e3a]");
});
