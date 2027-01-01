// The agent's own `/goal`: it goes on by itself, in turns no message asked for (on Copilot, within the message's own),
// until its model says that the goal is met, which this one never does.
import { shellCall, textOf, toolCall } from "./model.mjs";
import { completed } from "./driver.mjs";

/** What an agent asks its model apart from the work: whether the goal is met. */
const REVIEW = /reviewer for the session's goal|stopping condition|goal (evaluator|judge|verifier)/iu;
/** A reason of its own each time: OpenCode pauses a goal whose reviewer says the same thing three times. */
let reviews = 0;
const notMet = () => JSON.stringify({ verdict: "continue", reason: `step ${++reviews} is missing`, next_step: "run the next step" });
const STEPS = 3;
/** What ends the mark of a message sent while the agent goes on towards its goal, and what the model replies to it. */
const MESSAGE = "-MESSAGE";
const REPLY = "still on it";

/** What `body` makes of a new bot sent its goal (`sent`), with every card it asks on allowed meanwhile. */
async function withGoal(t, mark, body) {
  const bot = await t.bot();
  const cards = t.answerCards(bot.id, "allow_once");
  try {
    return await body(bot, t.send(bot.id, `/goal ${mark}: run steps for ever`, 60));
  } finally {
    cards.stop();
  }
}

/** A bot told to stop as the answer of its goal's first round is in: no turn runs then, and its agent is about to begin
 * the next. Qwen Code begins it in that same moment, so its bot never reads as idle: there the Stop is pressed as the model
 * is asked for that answer, and crosses the round's end. None on Copilot, whose rounds are all in the message's own turn. */
async function stoppedBetweenRounds(t, mark) {
  if (t.backend === "copilot") return [];
  return withGoal(t, mark, async (bot, sent) => {
    if (t.backend === "qwen") await t.until(() => t.requests(mark).length >= 2, "the first round's answer", 20);
    else completed(await sent.done);
    await t.api("stop", { botId: bot.id });
    await sent.done;
    return [bot];
  });
}

/** Has a bot that goes on towards its goal answer a message between two of its rounds, though it never gets there. Says
 * whether it goes on after that. Not on Copilot and OpenCode, whose whole goal is one turn that a message waits for. */
async function answersBetweenRounds(t, mark) {
  if (["copilot", "opencode"].includes(t.backend)) return "";
  return withGoal(t, mark, async (bot, sent) => {
    await t.until(() => t.requests(mark).length >= 2 * STEPS, `${STEPS} steps before the message`, 200, 120);
    await t.api("send", { botId: bot.id, text: `${mark}${MESSAGE}: are you still on it?` });
    const replied = async () => (await t.history(bot.id)).some((e) => e.kind === "agent" && textOf(e.data.text).includes(REPLY));
    await t.until(replied, "the reply to a message sent while the goal goes on", 200, 60);
    const asked = () => t.everyRequest().filter((r) => r.mark?.startsWith(mark)).length;
    const answered = asked();
    // Said, not judged. Kilo begins its next round some 5 s after one.
    const goesOn = await t.until(() => asked() > answered, "the goal to go on", 200, 10).then(() => true, () => false);
    await t.api("stop", { botId: bot.id });
    await sent.done;
    await t.idle(bot.id);
    return `; a message between two rounds is answered and ${goesOn ? "the goal goes on" : "ends the goal"}`;
  });
}

export const goal = {
  name: "goal",
  agents: ["codex", "copilot", "dsh", "kilo", "opencode", "qwen"],
  model(request, { mark }) {
    const last = request.messages.at(-1);
    if (REVIEW.test(textOf(last?.content))) return { content: notMet() };
    if (mark.endsWith(MESSAGE)) return { content: REPLY };
    // DeepSeek Harness has its model take the goal on.
    const offered = (request.tools ?? []).some((tool) => tool.function.name === "create_goal");
    const took = request.messages.some((m) => (m.tool_calls ?? []).some((c) => c.function?.name === "create_goal"));
    if (offered && !took) return toolCall(request, /^create_goal$/u, { objective: "run steps for ever" });
    return last?.role === "tool" && !textOf(last.content).startsWith('{"goal":') ? { content: "a step is done" } : shellCall(request, "echo step");
  },
  async run(t, mark) {
    const bot = await t.bot();
    const cards = t.answerCards(bot.id, "allow_once");
    try {
      // Copilot tells its commands a moment after a chat opens: until then `/goal` is a message like any other.
      completed(await t.send(bot.id, "CODYNC-NEXT: hello").done);
      const bots = [bot, ...(await stoppedBetweenRounds(t, `${mark}-BETWEEN`))];
      const message = await answersBetweenRounds(t, `${mark}-ASKED`);
      const asked = () => t.requests(mark).length;
      const sent = t.send(bot.id, `/goal ${mark}: run steps for ever`, 60);
      await t.until(() => asked() >= 2 * STEPS, `${STEPS} steps`, 200, 120);
      await t.until(async () => (await t.state(bot.id))?.status === "working", "the bot to show that it works", 100, 20);
      const approved = (await t.history(bot.id)).filter((e) => e.kind === "permission" && e.data.status !== "expired").length;
      const steps = asked();
      const at = Date.now();
      await t.api("stop", { botId: bot.id });
      await t.idle(bot.id);
      const took = ((Date.now() - at) / 1000).toFixed(1);
      await sent.done;
      const stopped = t.everyRequest().length;
      // sleep-ok: checks that nothing happens: Kilo begins its next round some 5 s after one, the others at once.
      await t.sleep(10_000);
      const more = t.everyRequest().slice(stopped);
      if (more.length) throw new Error(`the agent asked its model ${more.length} more times after the Stop: ${more.map((r) => r.mark).join(", ")}`);
      for (const { id } of bots) if ((await t.state(id))?.status !== "idle") throw new Error(`the bot ${id} works again after the Stop`);
      const next = await t.send(bot.id, "CODYNC-NEXT: are you there?", 30).done;
      if (next.status !== "timeout") completed(next);
      const answered = t.everyRequest().length;
      // sleep-ok: the window in which an agent whose goal the message revived goes on: said, not judged.
      await t.sleep(5000);
      const revived = next.status === "timeout" || t.everyRequest().length > answered;
      await t.api("stop", { botId: bot.id });
      return `stopped in ${took} s after ${steps} model requests and ${approved} cards, none after; the next message ${revived ? "revives the goal" : "leaves it stopped"}${message}`;
    } finally {
      cards.stop();
    }
  },
};
