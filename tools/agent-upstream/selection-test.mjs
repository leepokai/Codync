// Self-check for what check.mjs selects (selection.mjs): node tools/agent-upstream/selection-test.mjs
import { SCENARIOS } from "./scenarios.mjs";
import { checkSelection, restartBetween, scenariosOf } from "./selection.mjs";

let failures = 0;
const check = (ok, what) => {
  if (!ok) {
    failures++;
    console.error("FAIL", what);
  }
};
const throws = (run) => {
  try {
    run();
    return false;
  } catch {
    return true;
  }
};

const accepted = { "codex-acp": { backend: "codex" }, "claude-acp": { backend: "claude" }, cursor: { backend: "cursor", real: true } };
const all = [{ name: "turn" }, { name: "deny" }, { name: "plan", agents: ["claude"] }, { name: "real-turn", real: true, agents: ["cursor"] }];

check(!throws(() => checkSelection(accepted, all, null, null)), "every agent, every scenario runs");
check(!throws(() => checkSelection(accepted, all, "codex", ["turn", "deny"])), "one backend's scenarios run");
check(!throws(() => checkSelection(accepted, all, null, ["plan"])), "a scenario one agent runs, on every agent");
check(throws(() => checkSelection(accepted, all, "codex-cli", null)), "a backend accepted.json lacks is refused, not a green run of nothing");
check(throws(() => checkSelection(accepted, all, "codex", ["plan"])), "scenarios the backend doesn't run are refused, not a green run of nothing");
check(throws(() => checkSelection(accepted, all, null, ["nope"])), "an unknown scenario is refused");
check(scenariosOf(all, "codex", null).map((s) => s.name).join() === "turn,deny", "a backend runs only the scenarios open to it");
check(scenariosOf(all, "claude", ["plan"]).map((s) => s.name).join() === "plan", "picked scenarios narrow the list");
check(scenariosOf(all, "cursor", null, true).map((s) => s.name).join() === "real-turn", "a real agent runs only its real scenario, no mocked one");
check(!scenariosOf(all, "codex", null).some((s) => s.real), "a mocked agent never runs a real scenario");
check(!throws(() => checkSelection(accepted, all, "cursor", null)), "a real agent runs when named");
check(throws(() => checkSelection(accepted, all, null, ["real-turn"])), "a real scenario never runs without naming its agent");
check(throws(() => checkSelection(accepted, all, "cursor", ["turn"])), "a mocked scenario picked for a real agent is refused, not its real turn instead");

check(restartBetween("kilo", "warm-patch", "mode-switch"), "Kilo releases earlier bots before the mode matrix");
check(restartBetween("kilo", "mode-switch", "compact-command"), "Kilo releases the mode matrix before compacting");
check(!restartBetween("kilo", "compact-command", "resume"), "other Kilo scenarios keep their host");
check(!restartBetween("claude", "mode-switch", "resume"), "other adapters keep their host");

// A compacted bot can still be asking the shared model when the next scenario starts.
for (const backend of ["qwen", "kilo", "codex", "copilot"]) {
  const order = scenariosOf(SCENARIOS, backend, ["goal", "compact-command"]).map((s) => s.name);
  check(order.join() === "goal,compact-command", `${backend} checks for silence before compaction can flush memory`);
}

if (failures) {
  console.error(`selection: ${failures} check(s) failed`);
  process.exit(1);
}
console.log("selection: all checks passed");
