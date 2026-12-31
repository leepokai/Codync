// Compare orchestration only. The model sees the real CLI's tool schemas and never sends an agent prompt.
import { toolCall, toolResult } from "./model.mjs";
import { completed } from "./driver.mjs";

const script = `export const meta = {name:"Check", description:"Check workflow functions"}
const items = await pipeline([2,1], v => v+1, (prev,item,index) => prev+item+index);
const errors = await parallel([() => { throw new Error("draft") }, () => 5]);
const unchanged = await pipeline([7]);
const methods = [unchanged[0], typeof setTimeout, typeof console, typeof Set, typeof Map, typeof budget.spent, typeof budget.remaining, budget.total === null, budget.spent() >= 0, String(budget.remaining())];
return "TRACE-" + [items.join("-"), errors[0] === null ? "null" : "fail", errors[1], args.sample, ...methods].join("-");`;
const args = { sample: 42 };

export const workflow = {
  name: "workflow",
  agents: ["claude"],
  model(request, { after }) {
    if (toolResult(after)) return { content: "Workflow started" };
    return toolCall(request, /^Workflow$/u, { script, args });
  },
  async run(t, mark) {
    const made = await t.api("createWorkflow", { title: "Check", script });
    const run = await t.api("startWorkflowRun", { id: made.workflow.id, requestId: "trace", args });
    const trace = run.run.output;
    if (!trace?.startsWith("TRACE-")) throw new Error("Missing host workflow result");
    const bot = await t.bot();
    const cards = t.answerCards(bot.id, "allow_once");
    try {
      completed(await t.send(bot.id, mark + ": run the workflow and report its return value").done);
      // Claude reports the return value in a later task notification, after the tool returns.
      await t.until(() => t.everyRequest().some(r => r.raw.includes(trace)), "Claude workflow result " + trace, 500, 20);
      await t.until(async () => {
        const { runs } = await t.api("workflowNativeRuns", {});
        const found = runs.find(r => r.botId === bot.id && r.status === "done");
        if (!found) return false;
        const { run } = await t.api("workflowNativeRun", { runId: found.id });
        return run.readOnly && run.source === "claude" && run.id === found.id;
      }, "the read-only Claude run", 500, 20);
    } finally {
      cards.stop();
    }
    return trace;
  },
};
