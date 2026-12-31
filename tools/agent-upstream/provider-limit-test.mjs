// node --test tools/agent-upstream/provider-limit-test.mjs
import assert from "node:assert/strict";
import test from "node:test";
import { LOCKED, SPENT } from "./agents.mjs";
import { SCENARIOS } from "./scenarios.mjs";

const usedUp = { agent: "opencode", reason: "usageLimit", model: `${SPENT.provider}/${SPENT.model}` };
const refused = { agent: "opencode", reason: "providerAuth", model: `${LOCKED.provider}/${LOCKED.model}` };

/** The scenario on a host that moved the bot on as it should, with `resting` on the bot's login. */
const run = (resting) => SCENARIOS.find((scenario) => scenario.name === "provider-limit").run({
  backend: "opencode",
  bot: async () => ({ id: "bot" }),
  send: () => ({ done: Promise.resolve({ status: "completed", reply: "fallback-ok" }) }),
  history: async () => [{ kind: "notice", data: { agentSwitch: { reason: "usageLimit" } } }],
  requests: () => [{ model: SPENT.model }],
  state: async () => ({ resting }),
}, "CODYNC-PROVIDER-LIMIT");

test("a model that an earlier scenario left resting on the login doesn't fail provider-limit", async () => {
  assert.match(await run([refused, usedUp]), /spent\/used-up rests/u);
});

test("provider-limit fails when the login rests, or the used-up model doesn't", async () => {
  await assert.rejects(run([{ agent: "opencode", reason: "usageLimit" }, usedUp]), /not its login/u);
  await assert.rejects(run([refused]), /spent\/used-up should rest/u);
});
