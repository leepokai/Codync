// Self-check for what check.mjs selects (selection.mjs): node tools/agent-upstream/selection-test.mjs
import { checkSelection, scenariosOf } from "./selection.mjs";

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

const accepted = { "codex-acp": { backend: "codex" }, "claude-acp": { backend: "claude" } };
const all = [{ name: "turn" }, { name: "deny" }, { name: "plan", agents: ["claude"] }];

check(!throws(() => checkSelection(accepted, all, null, null)), "every agent, every scenario runs");
check(!throws(() => checkSelection(accepted, all, "codex", ["turn", "deny"])), "one backend's scenarios run");
check(!throws(() => checkSelection(accepted, all, null, ["plan"])), "a scenario one agent runs, on every agent");
check(throws(() => checkSelection(accepted, all, "codex-cli", null)), "a backend accepted.json lacks is refused, not a green run of nothing");
check(throws(() => checkSelection(accepted, all, "codex", ["plan"])), "scenarios the backend doesn't run are refused, not a green run of nothing");
check(throws(() => checkSelection(accepted, all, null, ["nope"])), "an unknown scenario is refused");
check(scenariosOf(all, "codex", null).map((s) => s.name).join() === "turn,deny", "a backend runs only the scenarios open to it");
check(scenariosOf(all, "claude", ["plan"]).map((s) => s.name).join() === "plan", "picked scenarios narrow the list");

if (failures) {
  console.error(`selection: ${failures} check(s) failed`);
  process.exit(1);
}
console.log("selection: all checks passed");
