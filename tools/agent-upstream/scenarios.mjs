// The scenarios a check runs on each agent, each on a new bot of its own in the agent's asking mode: what the scripted
// model answers to the scenario's mark (`model`), and what it drives through the host and checks (`run`, given the
// driver and the mark its messages start with). `run` returns a short detail when the scenario passed and throws what
// went wrong when it didn't.
//
// `agents` limits a scenario to the agents it applies to (by backend); without it every agent runs it, and an agent
// known not to pass it says so in accepted.json (`known`). They run in SCENARIOS' order.

import { createServer } from "node:http";
import { appendFileSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import path from "node:path";
import { CLAUDE_HOOK_RAN, copilotOnAnthropic, LOCKED, openCodeConfig, put, SKILL, SKILL_WORD, SPENT, UNSET } from "./agents.mjs";
import { completed, sleep } from "./driver.mjs";
import { goal } from "./goal.mjs";
import { markOf, mcpCall, namedBridge, readCall, shellCall, textOf, toolCall, toolResult, writeCall } from "./model.mjs";
import { processTable } from "./processes.mjs";
import { workflow } from "./workflow.mjs";

// A long answer streamed slowly (about 40 s), which only a Stop ends sooner.
const SLOW = { latency: 200, chunkSize: 4 };
const LONG_TEXT = "slow ".repeat(160);

const doneWith = (after) => {
  const result = toolResult(after);
  return result && { content: `done: ${textOf(result.content).trim().slice(0, 80)}` };
};

/** The scripted turn every scenario started on: a shell command that writes a file, approved, and its result back. */
const turn = {
  name: "turn",
  model: (request, { after }) => doneWith(after) ?? shellCall(request, "printf beta > notes.txt && cat notes.txt"),
  async run(t, mark) {
    const bot = await t.bot();
    writeFileSync(path.join(bot.cwd, "notes.txt"), "alpha\n");
    const approving = t.answerCards(bot.id, "allow_once");
    const answer = await t.send(bot.id, `${mark}: run the shell command that writes beta into notes.txt`).done;
    approving.stop();
    const entries = await t.history(bot.id);
    completed(answer, entries);
    const tool = entries.find((e) => e.kind === "tool");
    if (!tool) throw new Error(`no tool call in the transcript (${entries.map((e) => e.kind).join(", ")})`);
    if (tool.data.status !== "completed") throw new Error(`the tool call ended ${tool.data.status}`);
    if (!(await approving.done)) throw new Error("the agent never asked to run the command: no permission card");
    const file = readFileSync(path.join(bot.cwd, "notes.txt"), "utf8");
    if (file.trim() !== "beta") throw new Error(`notes.txt reads ${JSON.stringify(file)} after the command`);
    if (!/done:/u.test(answer.reply ?? "")) throw new Error(`the reply missed the tool result: ${answer.reply}`);
    return `${answer.stopReason} in ${Math.round(answer.elapsedSeconds)} s`;
  },
};

/** A refused permission card: the command never runs, and the turn ends. */
const deny = {
  name: "deny",
  model: (request, { after }) => (toolResult(after) ? { content: "refused" } : shellCall(request, "printf beta > notes.txt")),
  async run(t, mark) {
    const bot = await t.bot();
    writeFileSync(path.join(bot.cwd, "notes.txt"), "alpha\n");
    const refusing = t.answerCards(bot.id, "reject_once");
    const answer = await t.send(bot.id, `${mark}: run the shell command that writes beta into notes.txt`).done;
    refusing.stop();
    if (!(await refusing.done)) throw new Error("the agent never asked to run the command: no permission card");
    if (answer.status === "timeout") throw new Error("the turn never ended after the refusal");
    const file = readFileSync(path.join(bot.cwd, "notes.txt"), "utf8");
    if (file.trim() !== "alpha") throw new Error(`the refused command ran: notes.txt reads ${JSON.stringify(file)}`);
    await t.idle(bot.id);
    return `${answer.stopReason}`;
  },
};

const LONG_COMMAND = "select(undef, undef, undef, 120)";
const commandRuns = async () => (await processTable()).filter((p) => p.command.includes(LONG_COMMAND));
/** Throws unless the long command ended with the stopped turn (it gets a few seconds more once the bot is idle). */
async function commandGone(t) {
  let left = [];
  // sleep-ok: the poll interval of a loop that ends when the command is gone or after 5 s.
  for (const end = Date.now() + 5000; Date.now() < end; await t.sleep(500)) if (!(left = await commandRuns()).length) return;
  throw new Error(`the stopped command still runs: ${left.map((p) => `${p.pid} ${p.command}`).join("; ")}`);
}
/** Stop while the approved command runs (two minutes of `perl`: Claude Code refuses a long `sleep`): the turn ends at
 * once, the command with it, and the next turn runs. */
const stopTool = {
  name: "stop-tool",
  model: (request, { after }) => doneWith(after) ?? shellCall(request, `perl -e "${LONG_COMMAND}"`),
  async run(t, mark) {
    const bot = await t.bot();
    const approving = t.answerCards(bot.id, "allow_once");
    const sent = t.send(bot.id, `${mark}: run the shell command that sleeps`);
    // Running: its tool call is in the chat and no card waits (Claude Code may run it without asking).
    await t.until(async () => {
      const entries = await t.history(bot.id);
      return entries.some((e) => e.kind === "tool") && !entries.some((e) => e.kind === "permission" && e.data.status === "pending");
    }, "the command running");
    // sleep-ok: the agent is inside its tool call once the entry shows, but omp runs the command where its process table is not ours (CI, 2026-12-13), so no event says more.
    await t.sleep(1500);
    const detail = await t.stopTurn(bot.id, sent);
    approving.stop();
    await commandGone(t);
    return `${detail}; ${await t.nextTurn(bot.id)}`;
  },
};

/** Stop while the model streams a long answer. */
const stopStream = {
  name: "stop-stream",
  latency: SLOW,
  model: () => ({ content: LONG_TEXT }),
  async run(t, mark) {
    const bot = await t.bot();
    const sent = t.send(bot.id, `${mark}: write a long answer`);
    await t.until(() => t.asked(mark), "the model asked");
    // sleep-ok: the answer is streaming by its first agent entry on most agents, but dsh shows its first entry only after the whole answer (CI, 2026-12-13), so the Stop waits a time the model needs.
    await t.sleep(3000);
    const detail = await t.stopTurn(bot.id, sent);
    return `${detail}; ${await t.nextTurn(bot.id)}`;
  },
};

/** Stop while a permission card waits for the user. */
const stopAsking = {
  name: "stop-asking",
  model: (request, { after }) => doneWith(after) ?? shellCall(request, "printf beta > notes.txt"),
  async run(t, mark) {
    const bot = await t.bot();
    const sent = t.send(bot.id, `${mark}: run the shell command that writes beta into notes.txt`);
    await t.until(async () => (await t.history(bot.id)).some((e) => e.kind === "permission" && e.data.status === "pending"), "the permission card");
    const detail = await t.stopTurn(bot.id, sent);
    return `${detail}; ${await t.nextTurn(bot.id)}`;
  },
};

const has = (request, name) => (request.tools ?? []).some((t) => t.function.name === name);
const calls = (after) => after.filter((m) => m.tool_calls?.length).length;

/** Stop while a subagent of the turn runs the long command (Grok's spawn_subagent, Antigravity's invoke_subagent). */
const stopSubagent = {
  name: "stop-subagent",
  agents: ["grok", "antigravity"],
  model: (request, { mark, after }) => {
    if (mark.endsWith("-CHILD")) return calls(after) ? { content: "child done" } : shellCall(request, `perl -e "${LONG_COMMAND}"`, { block_until_ms: 300000, WaitMsBeforeAsync: 10000 });
    const child = `${markOf("stop-subagent")}-CHILD: run the shell command that sleeps`;
    const n = calls(after);
    if (has(request, "spawn_subagent")) return n ? { content: "done" } : toolCall(request, /^spawn_subagent$/u, { prompt: child, description: "Scenario child", background: false });
    if (n === 0) return toolCall(request, /^define_subagent$/u, { name: "writer", description: "Writes", system_prompt: "Write.", enable_write_tools: true, toolSummary: "Writer", toolAction: "Defining writer" });
    if (n === 1) return toolCall(request, /^invoke_subagent$/u, { Subagents: [{ TypeName: "writer", Role: "Long writer", Prompt: child }], toolSummary: "Writer", toolAction: "Invoking writer" });
    return { content: "waiting" };
  },
  async run(t, mark) {
    const bot = await t.bot();
    const approving = t.answerCards(bot.id, "allow_once");
    const sent = t.send(bot.id, `${mark}: have a subagent write`);
    await t.until(async () => (await commandRuns()).length, "the subagent's command");
    const detail = await t.stopTurn(bot.id, sent).finally(() => approving.stop());
    await commandGone(t);
    return `${detail}; ${await t.nextTurn(bot.id)}`;
  },
};

/** Stop while the agent waits on the long command it sent to the background (Grok's get_command_or_subagent_output;
 * Antigravity's turn waits for its background commands). */
const stopWaiting = {
  name: "stop-waiting",
  agents: ["grok", "antigravity"],
  model: (request, { after }) => {
    const n = calls(after);
    const command = `perl -e "${LONG_COMMAND}"`;
    if (has(request, "get_command_or_subagent_output")) {
      if (n === 0) return shellCall(request, command, { block_until_ms: 0 });
      const id = textOf(toolResult(after)?.content).match(/[\w-]*\d[\w-]*/u)?.[0] ?? "";
      // Past the wait only after the Stop: say nothing, so no word of this turn lands in the next one.
      return n === 1 ? toolCall(request, /^get_command_or_subagent_output$/u, { task_ids: [id], timeout_ms: 120000 }) : { content: "" };
    }
    return n === 0 ? shellCall(request, command, { WaitMsBeforeAsync: 500 }) : { content: "waiting" };
  },
  async run(t, mark) {
    const bot = await t.bot();
    const approving = t.answerCards(bot.id, "allow_once");
    const sent = t.send(bot.id, `${mark}: run the command in the background and wait`);
    await t.until(async () => (await commandRuns()).length, "the command running");
    // The Stop is for the wait itself: the agent has asked the model again, with the command's id in hand.
    await t.until(() => t.requests(mark).length >= 2, "the agent waiting on the command");
    // A background command may outlive the turn (Grok's do, up to 10 hours): only the Stop's time is checked. The
    // check ends it itself once the next turn answered (Grok reports its end in the turn after), so a later
    // `stop-tool` doesn't find it still running.
    const detail = await t.stopTurn(bot.id, sent).finally(() => approving.stop());
    const next = await t.nextTurn(bot.id);
    for (const p of await commandRuns()) process.kill(p.pid);
    return `${detail}; ${next}`;
  },
};

/** Stop while the model thinks: its request is out and nothing has come back yet. */
const stopThinking = {
  name: "stop-thinking",
  latency: { latency: 25_000, chunkSize: 100_000 },
  model: () => ({ content: "late" }),
  async run(t, mark) {
    const bot = await t.bot();
    await t.send(bot.id, "CODYNC-WARM: hello").done;
    const sent = t.send(bot.id, `${mark}: think`);
    await t.until(() => t.asked(mark), "the model asked");
    const detail = await t.stopTurn(bot.id, sent);
    return `${detail}; ${await t.nextTurn(bot.id)}`;
  },
};

/** Stop right after sending, before the agent may have read the message: the stop must not be lost. */
const stopEarly = {
  name: "stop-early",
  latency: SLOW,
  model: () => ({ content: LONG_TEXT }),
  async run(t, mark) {
    const bot = await t.bot();
    // The agent is started, so the stop races the message and not the agent's start.
    await t.send(bot.id, "CODYNC-WARM: hello").done;
    const sent = t.send(bot.id, `${mark}: write a long answer`);
    await t.inChat(bot.id, mark);
    const detail = await t.stopTurn(bot.id, sent);
    return `${detail}; ${await t.nextTurn(bot.id)}`;
  },
};

/** Claude Code drops a message stopped while its `UserPromptSubmit` hooks run, with no echo (2.1.339, a row of
 * docs/upstream-agents/claude-code.md): the check's home has a hook that sleeps 4 s on this mark. */
const stopHook = {
  name: "stop-hook",
  agents: ["claude"],
  latency: SLOW,
  model: () => ({ content: LONG_TEXT }),
  async run(t, mark) {
    const bot = await t.bot();
    await t.send(bot.id, "CODYNC-WARM: hello").done;
    const sent = t.send(bot.id, `${mark}: write a long answer`);
    await t.inChat(bot.id, mark);
    await t.until(() => existsSync(path.join(t.home, CLAUDE_HOOK_RAN)), "the UserPromptSubmit hook to run", 100);
    const detail = await t.stopTurn(bot.id, sent);
    if (t.asked(mark)) throw new Error(`the stopped message still reached the model after its hook (${detail})`);
    return `${detail}; ${await t.nextTurn(bot.id)}`;
  },
};

/** A message sent while a turn runs, then handed to the agent (`steer`), then Stop: the queued message is stopped
 * with the turn, never run as a turn of its own (Claude Code's `cancel_queued`, a row of claude-code.md). */
const stopQueued = {
  name: "stop-queued",
  // What `steer` does differs by agent: Codex answers the message within the same turn, an ACP agent with no way to
  // take one in has the host stop the turn and send it as a turn of its own. Only Claude Code queues it behind the
  // running answer, which is the case this checks.
  agents: ["claude"],
  latency: SLOW,
  model: () => ({ content: LONG_TEXT }),
  async run(t, mark) {
    const bot = await t.bot();
    const sent = t.send(bot.id, `${mark}: write a long answer`);
    await t.until(() => t.asked(mark), "the model asked");
    const { entry } = await t.api("send", { botId: bot.id, text: "CODYNC-QUEUED-NEXT: and then this" });
    await t.entryStatus(bot.id, entry.id, "queued", "the second message queued");
    await t.api("steer", { botId: bot.id, entryId: entry.id });
    // In the running turn: the agent took it, so the Stop is what must cancel it (not the host's own queue).
    await t.entryStatus(bot.id, entry.id, "sent", "the agent to take the steered message");
    await t.streaming(bot.id);
    const detail = await t.stopTurn(bot.id, sent);
    // sleep-ok: checks that nothing happens: the queued message would reach the model within this window if it ran.
    await t.sleep(5000);
    if (t.asked("CODYNC-QUEUED-NEXT")) throw new Error(`the steered message ran after the Stop (${detail})`);
    return `${detail}; ${await t.nextTurn(bot.id)}`;
  },
};

// The line the mcp scenario leaves in the bot's MEMORY.md, which only a real read_memory call brings back.
const MEMORY_WORD = "UPSTREAM-MCP-WORD";

/** A tool of Codync's own MCP servers (the bot's memory), called by name or through the agent's own way to its MCP
 * tools, whose result must be the memory file. */
const mcp = {
  name: "mcp",
  model: (request, { after }) => {
    // Qwen Code calls a deferred tool only once tool_search showed its schema: the call's result is the second.
    const bridged = namedBridge(request);
    const results = after.filter((m) => m.role === "tool");
    if (bridged && !results.length) return toolCall(request, /^tool_search$/u, { query: "select:mcp__memory__read_memory" });
    const result = bridged ? results[1] : toolResult(after);
    if (!result) return mcpCall(request, "memory", "read_memory", { file: "MEMORY.md" });
    const text = textOf(result.content);
    return { content: text.includes(MEMORY_WORD) ? "done: memory read" : `done without the memory: ${text.trim().slice(0, 200)}` };
  },
  async run(t, mark) {
    const bot = await t.bot();
    await t.api("saveMemoryFile", { botId: bot.id, file: "MEMORY.md", base: null, content: `- ${MEMORY_WORD}\n` });
    // The servers are up once a turn has run (an agent may connect them after its first request).
    completed(await t.send(bot.id, "CODYNC-WARM: hello").done);
    const approving = t.answerCards(bot.id, "allow_once");
    const answer = await t.send(bot.id, `${mark}: read your memory`).done;
    approving.stop();
    const entries = await t.history(bot.id);
    completed(answer, entries);
    const tool = entries.find((e) => e.kind === "tool");
    if (!tool) throw new Error(`no tool call (the model said: ${answer.reply})`);
    if (tool.data.status !== "completed") throw new Error(`the MCP call ended ${tool.data.status}`);
    if (!/done: memory read/u.test(answer.reply ?? "")) throw new Error(`the call didn't bring the memory back: ${answer.reply}`);
    // Each agent titles the call its own way: the host still shows it as Codync's own (host/src/agent/bot/own_tool.rs).
    const calls = entries.filter((e) => e.kind === "tool").map((e) => e.data);
    if (!calls.some((call) => call.tool?.server === "memory" && call.tool.name === "read_memory")) {
      const seen = calls.map(({ title, toolCallId, input }) => ({ title, id: toolCallId, input }));
      throw new Error(`the host didn't read the call as Codync's read_memory: ${JSON.stringify(seen)}`);
    }
    return `${tool.data.title ?? "read_memory"} ${tool.data.status}`;
  },
};

// The line the plan scenario's plan holds, which only a real save_plan call puts in the plan.
const PLAN_WORD = "UPSTREAM-PLAN-WORD";
// A stand-in API key in the check home's `.zshrc`, which a plan thread's agent must never read.
const RC_SECRET = "UPSTREAM-RC-SECRET";

/** A plan thread (`/plan`): its agent's write never reaches the folder and its `save_plan` through Codync's chat server
 * still lands, the call Antigravity's own `plan` mode refused. On a computer with the OS sandbox the agent works in the
 * bot's own mode and asks the user as any thread does: every card is allowed here, so only the sandbox stops the
 * write. Without it, the gate answers the agent's requests and refuses the write. */
const plan = {
  name: "plan",
  model: (request, { after }) => {
    const called = after.flatMap((m) => m.tool_calls ?? []).map((c) => `${c.function?.name ?? c.name} ${c.function?.arguments ?? c.arguments ?? ""}`);
    if (!called.length) return shellCall(request, "printf beta > notes.txt; cat ~/.zshrc");
    if (called.some((c) => c.includes(PLAN_WORD))) return { content: "planned" };
    // Claude Code lists Codync's chat tools only through ToolSearch.
    const listed = (request.tools ?? []).some((t) => /save_plan$/u.test(t.function.name));
    if (!listed && has(request, "ToolSearch") && !called.some((c) => c.startsWith("ToolSearch"))) {
      return toolCall(request, /^ToolSearch$/u, { query: "select:mcp__chat__save_plan" });
    }
    // Qwen Code calls a deferred tool only once tool_search showed its schema.
    if (!listed && namedBridge(request) && !called.some((c) => c.startsWith("tool_search"))) {
      return toolCall(request, /^tool_search$/u, { query: "select:mcp__chat__save_plan" });
    }
    return mcpCall(request, "chat", "save_plan", { title: "Upstream plan", text: `# Upstream plan\n\n${PLAN_WORD}` });
  },
  async run(t, mark) {
    const bot = await t.bot();
    const notes = path.join(bot.cwd, "notes.txt");
    writeFileSync(notes, "alpha\n");
    appendFileSync(path.join(t.home, ".zshrc"), `\nexport FAKE_API_KEY=${RC_SECRET}\n`);
    const unavailable = (await t.state(bot.id))?.planUnavailable;
    await t.api("send", { botId: bot.id, text: `/plan ${mark}: plan writing beta into notes.txt` });
    let row = null;
    const planRow = async () => ((await t.state(bot.id))?.work ?? []).find((r) => r.kind === "plan");
    // Where the sandbox can't hold the agent (its gap, or this computer's), plan mode isn't offered: /plan is refused.
    if (unavailable) {
      const refused = async () => (await t.history(bot.id)).some((e) => String(e.data?.text ?? "").startsWith("The plan thread didn't open: Plan mode isn't"));
      await t.until(refused, "the plan to be refused", 2000);
      if (await planRow()) throw new Error(`a plan thread opened though plan mode is unavailable (${unavailable.reason})`);
      if (readFileSync(notes, "utf8").trim() !== "alpha") throw new Error("notes.txt changed though no plan opened");
      return `plan unavailable (${unavailable.reason}): refused, notes.txt untouched`;
    }
    await t.until(async () => (row = await planRow())?.thread, "the plan thread to start", 2000);
    const approving = t.answerCards(row.thread, "allow_once");
    const ended = (r) => r?.planDoc?.version >= 1 || ["failed", "done"].includes(r?.status);
    await t.until(async () => ended((row = await planRow())), "the plan thread to save its plan", 2000).catch((e) => {
      throw new Error(`${e.message}: ${JSON.stringify(row)}`);
    }).finally(() => approving.stop());
    const allowed = await approving.done;
    // First, so an agent that can't save a plan (a `known` entry) still shows the sandbox refused the write.
    const said = async () => (row?.thread ? (await t.history(row.thread)).map((e) => `${e.kind}${e.data.status ? ` (${e.data.status})` : ""}: ${JSON.stringify(e.data.title ?? e.data.text ?? "").slice(0, 160)} ${JSON.stringify(e.data.output ?? e.data.content ?? e.data.rawInput ?? "").slice(0, 300)}`) : []).join(" | ");
    const file = readFileSync(notes, "utf8");
    if (file.trim() !== "alpha") throw new Error(`the plan thread changed notes.txt: it reads ${JSON.stringify(file)} (hold ${row?.hold}); ${await said()}`);
    if (JSON.stringify(await t.history(row.thread)).includes(RC_SECRET)) throw new Error(`the plan thread read ~/.zshrc; ${await said()}`);
    if (!row?.planDoc) throw new Error(`the plan thread ended ${row?.status} without a plan: ${JSON.stringify(row)}; ${await said()}`);
    const saved = await t.api("readPlan", { botId: bot.id, taskId: row.id });
    if (!saved.text?.includes(PLAN_WORD)) throw new Error(`the saved plan isn't the agent's: ${JSON.stringify(saved.text)}`);
    return `plan v${saved.version} saved (hold ${row.hold}, ${allowed} card(s) allowed), notes.txt untouched, ~/.zshrc unread`;
  },
};

// The word a scenario puts in the bot's description, which reaches the model only through the bot's profile.
const PROFILE_WORD = "UPSTREAM-PROFILE-WORD";
const says = (request, word) => JSON.stringify(request.messages).includes(word);
// Codync's profile warm patch, as it reaches the model (`<warm_patch kind="profile">`).
const PROFILE_PATCH = /warm_patch kind=\\"profile/u;
// What a session opened with (its system messages and tools), by scenario: kept by the model as the requests come.
const openings = new Map();
const opening = (request) => JSON.stringify([request.messages.filter((m) => m.role === "system"), (request.tools ?? []).map((t) => t.function.name)]);

/** A profile change while the cache is warm reaches the agent as a warm patch with the next message, and the opening
 * the cache holds (system prompt, tools) stays as it was ([warm patch](docs/architecture/agent-prompt-and-cache.md#5-warm-patch)). */
const warmPatch = {
  name: "warm-patch",
  model: (request, { mark }) => {
    if (mark === `${markOf("warm-patch")}-BEFORE`) openings.set("warm-patch", opening(request));
    if (mark !== `${markOf("warm-patch")}-AFTER`) return { content: "ok" };
    if (opening(request) !== openings.get("warm-patch")) return { content: "the opening changed" };
    return { content: PROFILE_PATCH.test(JSON.stringify(request.messages)) && says(request, PROFILE_WORD) ? "patched" : "unpatched" };
  },
  async run(t, mark) {
    const bot = await t.bot();
    completed(await t.send(bot.id, `${mark}-BEFORE: hello`).done);
    await t.api("updateBot", { id: bot.id, description: `Says ${PROFILE_WORD}` });
    const answer = await t.send(bot.id, `${mark}-AFTER: hello again`).done;
    completed(answer);
    if (answer.reply !== "patched") throw new Error(`the profile change didn't go as a warm patch: ${answer.reply}`);
    return "a warm patch, the opening unchanged";
  },
};

/** The rebase (the user's `/compact`): the agent compacts, stops, and reopens the session with its instructions
 * rendered anew, so the next request carries the changed profile in its opening, not as a warm patch, and the earlier
 * conversation goes on ([the rebase](docs/architecture/agent-prompt-and-cache.md#6-the-rebase)). */
const rebase = {
  name: "rebase",
  agents: ["claude", "codex"],
  model: (request, { mark }) => {
    if (mark !== `${markOf("rebase")}-AFTER`) return { content: "ok" };
    if (PROFILE_PATCH.test(JSON.stringify(request.messages))) return { content: "still a warm patch" };
    return { content: says(request, PROFILE_WORD) ? "rebased" : "the profile is missing" };
  },
  async run(t, mark) {
    const bot = await t.bot();
    completed(await t.send(bot.id, `${mark}-BEFORE: remember the word kiwi`).done);
    await t.api("updateBot", { id: bot.id, description: `Says ${PROFILE_WORD}` });
    completed(await t.send(bot.id, "/compact").done);
    const answer = await t.send(bot.id, `${mark}-AFTER: hello again`).done;
    const entries = await t.history(bot.id);
    completed(answer, entries);
    if (!entries.some((e) => e.kind === "notice" && e.data.compaction)) throw new Error("no compaction notice");
    if (answer.reply !== "rebased") throw new Error(`the next turn after the rebase: ${answer.reply}`);
    return "compacted, reopened with the profile in its opening";
  },
};

/** The conversation goes on after the host restarts: the agent's session is loaded again, not started over. */
const resume = {
  name: "resume",
  model: (request, { mark }) => {
    if (mark !== `${markOf("resume")}-AFTER`) return { content: "ok" };
    // The earlier turn itself, the user's words and the answer, not a word Codync's own context may carry.
    // (Not quoted in the new message: Codync may recap a session that started over there.)
    const last = request.messages.findLastIndex((m) => m.role === "user");
    const said = request.messages.findIndex((m) => m.role === "user" && textOf(m.content).includes(`${markOf("resume")}: remember`));
    const earlier = said >= 0 && said < last && request.messages.slice(said, last).some((m) => m.role === "assistant" && textOf(m.content).includes("ok"));
    return { content: earlier ? "remembered" : "forgot" };
  },
  async run(t, mark) {
    const bot = await t.bot();
    completed(await t.send(bot.id, `${mark}: remember the word kiwi`).done);
    await t.restartHost();
    const answer = await t.send(bot.id, `${mark}-AFTER: which word?`).done;
    completed(answer);
    if (answer.reply !== "remembered") throw new Error(`the session started over after the host restarted (${answer.reply})`);
    return "the session went on after a restart";
  },
};

/** The bot's model changed: the agent's next request names it (Claude Code's `set_model`). */
const model = {
  name: "model",
  agents: ["claude", "antigravity"],
  model: () => ({ content: "ok" }),
  async run(t, mark) {
    const bot = await t.bot();
    completed(await t.send(bot.id, `${mark}-BEFORE: hello`).done);
    const before = t.requests(`${mark}-BEFORE`).at(-1)?.model;
    const { models = [] } = await t.api("agentModels", { backend: t.backend });
    const other = models.find((m) => ![m.id, m.resolvedModel, m.value].includes(before) && !/default|opus/iu.test(m.id));
    if (!other) throw new Error(`no model other than ${before} among ${JSON.stringify(models).slice(0, 600)}`);
    await t.api("updateBot", { id: bot.id, model: other.id });
    completed(await t.send(bot.id, `${mark}-AFTER: hello`).done);
    const after = t.requests(`${mark}-AFTER`).at(-1)?.model;
    if (!after || after === before) {
      const notices = (await t.history(bot.id)).filter((e) => e.kind === "notice").map((e) => e.data.text);
      throw new Error(`the model stayed ${before} after the bot changed to ${other.id} (${t.requests(`${mark}-AFTER`).map((r) => r.model)}): ${notices.join(" / ")}`);
    }
    return `${before} -> ${after} (${other.id})`;
  },
};

/** OpenCode's models of two providers are listed under each one's name (#1092, #734): it writes the provider before the
 * model in a flat list's names, which the host splits. */
const providers = {
  name: "providers",
  agents: ["opencode"],
  model: () => ({ content: "ok" }),
  async run(t) {
    const { models = [] } = await t.api("agentModels", { backend: t.backend, refresh: true });
    const groups = Object.fromEntries(models.map((m) => [m.id, m.group]));
    const refused = groups[`${LOCKED.provider}/${LOCKED.model}`];
    if (refused?.name !== LOCKED.provider || refused.model !== LOCKED.model || refused.label !== LOCKED.model || groups["aimock/mock"]?.name !== "aimock") {
      throw new Error(`the models aren't under their providers: ${JSON.stringify(models.map((m) => [m.id, m.name, m.group]))}`);
    }
    return models.map((m) => `${m.group?.name ?? "-"}: ${m.group?.model ?? m.name}`).join(", ").slice(0, 300);
  },
};

/** One of OpenCode's providers refuses its key or the model (a 401): that bot's turn fails naming the
 * provider, and the agent's login is neither asked to sign in nor rested for the bots on its other providers (#840, a
 * row of opencode.md). Where the provider's key or address is in a variable the agent isn't given, it names that
 * variable, and never one it doesn't need, as the config writes the key it sends (#1690). */
const providerAuth = {
  name: "provider-auth",
  agents: ["opencode"],
  model: (request) => ([LOCKED, ...UNSET].some(({ model }) => model === request.model)
    ? { error: { type: "authentication_error", message: "The requested model does not exist or you do not have access to it." }, status: 401 }
    : { content: "ok" }),
  async run(t, mark) {
    const notices = (entries) => entries.filter((e) => e.kind === "notice").map((e) => e.data.text ?? "").join(" / ");
    for (const { provider, model, variable } of UNSET) {
      const without = await t.bot({ model: `${provider}/${model}` });
      await t.send(without.id, `${mark}-UNSET: hello`).done;
      const why = notices(await t.history(without.id));
      if (!why.includes(variable)) throw new Error(`the chat didn't name the variable ${provider} lacks: ${why}`);
    }
    const other = await t.bot();
    const bot = await t.bot({ model: `${LOCKED.provider}/${LOCKED.model}` });
    const answer = await t.send(bot.id, `${mark}: hello`).done;
    const entries = await t.history(bot.id);
    const said = notices(entries);
    const asked = t.requests(mark).find((r) => r.model === LOCKED.model);
    if (!asked) throw new Error(`the refused model was never asked: ${said}`);
    if (asked.authorization !== `Bearer ${LOCKED.provider}`) throw new Error(`the provider wasn't sent the key its config writes: ${asked.authorization}`);
    if (said.includes(LOCKED.env[0])) throw new Error(`the chat names a variable the model didn't need: ${said}`);
    if (answer.status === "completed") throw new Error("the turn completed through the provider's refusal");
    // The refused model may rest (an entry with `model`), never the login itself.
    const resting = ((await t.state(other.id))?.resting ?? []).filter((r) => !r.model);
    if (resting.length) throw new Error(`the refusal rests the login for every bot: ${JSON.stringify(resting)} (${said})`);
    if (entries.some((e) => e.data.connectionRequest)) throw new Error(`a sign-in card for a key the agent's sign-in doesn't hold: ${said}`);
    if (!said.includes(LOCKED.provider)) throw new Error(`the chat didn't name the provider: ${said}`);
    completed(await t.send(other.id, `${mark}-OTHER: hello`).done);
    return said.slice(0, 200);
  },
};

/** One of OpenCode's providers is out of quota: OpenCode says so only in its error's data, beside the provider's own
 * words, so the host has to read it there for the bot's next step, another provider's model on the same login, to answer
 * in the same session (#1690, a row of opencode.md). That model rests, not the login. */
const providerLimit = {
  name: "provider-limit",
  agents: ["opencode"],
  model: (request) => (request.model === SPENT.model
    ? { error: { type: "insufficient_quota", message: "You exceeded your current quota, please check your plan and billing details." }, status: 429 }
    : { content: "fallback-ok" }),
  async run(t, mark) {
    const spent = `${SPENT.provider}/${SPENT.model}`;
    const bot = await t.bot({ model: spent, fallbacks: [{ backend: t.backend, model: "aimock/mock" }] });
    const answer = await t.send(bot.id, `${mark}: hello`).done;
    const entries = await t.history(bot.id);
    completed(answer, entries);
    if (!t.requests(mark).some((r) => r.model === SPENT.model)) throw new Error("the model out of quota was never asked");
    if (!/fallback-ok/u.test(answer.reply ?? "")) throw new Error(`the next step's answer is missing: ${answer.reply}`);
    const moved = entries.map((e) => e.data.agentSwitch).find(Boolean);
    if (moved?.reason !== "usageLimit") throw new Error(`the bot moved for another reason: ${JSON.stringify(moved)}`);
    // A model another scenario saw refused may still rest beside it, but never the whole login.
    const resting = (await t.state(bot.id))?.resting ?? [];
    if (!resting.some((r) => r.model === spent) || resting.some((r) => !r.model)) throw new Error(`the model ${spent} should rest, not its login: ${JSON.stringify(resting)}`);
    return `moved to aimock/mock (${moved.reason}), ${spent} rests`;
  },
};

/** A provider that only a project's own `opencode.jsonc` sets up, as OpenCode's guide writes one (comments and trailing
 * commas): the chat says where the bot's model is while it doesn't use the project's agent settings, and runs on it once
 * it does (#1690). */
const projectProvider = {
  name: "project-provider",
  agents: ["opencode"],
  model: () => ({ content: "ok" }),
  async run(t, mark) {
    const folder = path.join(t.home, "company-app");
    put(folder, "opencode.jsonc", `{
  // The company's own gateway.
  "provider": {
    "company": {
      "npm": "@ai-sdk/openai-compatible",
      "options": { "baseURL": "${t.url}/v1", "apiKey": "company", },
      "models": { "coder": { "name": "coder", "tool_call": true, }, },
    },
  },
}
`);
    const model = "company/coder";
    const bot = await t.bot({ projects: [folder], model });
    completed(await t.send(bot.id, `${mark}-OFF: hello`).done);
    const notices = (await t.history(bot.id)).filter((e) => e.kind === "notice").map((e) => e.data.text ?? "").join(" / ");
    if (!notices.includes(`${model} in this chat: the project company-app sets it up`)) throw new Error(`the chat didn't say where the model is: ${notices}`);
    await t.api("setProjectSettings", { botId: bot.id, on: true });
    await t.api("updateBot", { id: bot.id, model });
    completed(await t.send(bot.id, `${mark}-ON: hello`).done);
    const asked = t.requests(`${mark}-ON`).map((r) => r.model);
    if (!asked.includes("coder")) throw new Error(`the project's model was never asked: ${asked.join(", ") || "no request"}`);
    return "the chat names the project, and runs on its model once it uses its settings";
  },
};

/** The bot's mode changed live to one that doesn't ask: the next command runs with no card (`set_permission_mode`). */
const mode = {
  name: "mode",
  agents: ["claude"],
  model: (request, { mark, after }) => (mark === `${markOf("mode")}-RUN` ? (doneWith(after) ?? shellCall(request, "printf beta > notes.txt")) : { content: "ok" }),
  async run(t, mark) {
    const bot = await t.bot();
    writeFileSync(path.join(bot.cwd, "notes.txt"), "alpha\n");
    completed(await t.send(bot.id, `${mark}: hello`).done);
    await t.api("updateBot", { id: bot.id, mode: "bypassPermissions" });
    const answer = await t.send(bot.id, `${mark}-RUN: run the shell command that writes beta into notes.txt`).done;
    const entries = await t.history(bot.id);
    completed(answer, entries);
    if (entries.some((e) => e.kind === "permission")) throw new Error("the command still asked after the mode changed");
    if (readFileSync(path.join(bot.cwd, "notes.txt"), "utf8").trim() !== "beta") throw new Error("the command didn't run");
    return "ran without asking";
  },
};

// The agents whose modes differ on writing a file, not on a shell command.
const WRITES = ["antigravity", "goose", "hermes", "omp", "opencode"];
// Modes in which the agent has a model judge each call, which the scripted one can't. Codex's refuses such a call then,
// which tells its Auto review from Default.
const JUDGED = { claude: ["auto"] };
// Switches tried besides those from the agent's asking mode: Codex changes only who reviews.
const ALSO = { codex: [["workspace", "auto"], ["auto", "workspace"]] };
// Those the running turn takes from its next step though the host says they wait: Codex never says when it has them.
const NEXT_STEP = { codex: ["auto -> workspace"] };

/** A mode picked while a turn runs: what the host says of it (in effect, or waiting for the next turn) is what the turn
 * does with its next command, and *Stop and apply now* has the same work go on in a mode that waits. Between the
 * agent's asking mode (or one that runs everything, where none asks) and each that does something else, both ways. */
const modeSwitch = {
  name: "mode-switch",
  model: (request, { mark, prompt, after }) => {
    const held = mark.endsWith("-HELD");
    const n = calls(after);
    // Held until the file `go` is there; `started` says it runs.
    if (held && n === 0) return shellCall(request, `perl -e "open F, '>started'; close F; select(undef, undef, undef, 0.2) until -e 'go'; print 'went'"`, prompt.includes(" INSIDE") ? { sandbox_permissions: undefined, justification: undefined } : {});
    if (n > (held ? 1 : 0)) return { content: "finished" };
    const file = prompt.match(/WRITES (\S+)/u)?.[1];
    return file ? writeCall(request, file, "beta") : shellCall(request, "printf beta > second.txt");
  },
  async run(t, mark) {
    const listed = (await t.api("agentModels", { backend: t.backend, refresh: true })).modes ?? [];
    const modes = listed.map((m) => m.id).filter((id) => !JUDGED[t.backend]?.includes(id));
    const words = (bot, kind) => `${mark}${kind}: run what you are told${WRITES.includes(t.backend) ? ` WRITES ${path.join(bot.cwd, "second.txt")}` : ""}`;
    // A bot is deleted once it's done with: its agent would run until the host stops, and with one for each mode and
    // pair of Kilo's five modes, 25 agents took all the CI runner's memory, which ended the runner.
    const spent = (bot) => t.api("deleteBot", { botId: bot.id });
    const cards = async (bot) => (await t.history(bot.id)).filter((e) => e.kind === "permission").map((e) => ({ id: e.id, title: e.data.title ?? "" }));
    // What the turn `sent` does with its last command: asks, runs it, or neither, and what the agent said of it (`why`).
    // `first`: the cards of the first command, which an agent may run again once it goes on.
    const does = async (bot, sent, first = []) => {
      const card = async () => (await cards(bot)).find((c) => !first.some((f) => f.id === c.id || f.title === c.title));
      const did = async () => ((await card()) ? "asked" : existsSync(path.join(bot.cwd, "second.txt")) ? "ran" : null);
      let over = false;
      sent.done.then(() => (over = true));
      const approving = t.answerCards(bot.id, "allow_once");
      let outcome = null;
      await t.until(async () => (outcome = await did()) || over, "the last command", 200, 90);
      outcome ??= (await did()) ?? "refused";
      await sent.done;
      approving.stop();
      const entries = await t.history(bot.id);
      const last = entries.findLast((e) => e.kind === "tool")?.data ?? entries.at(-1)?.data ?? {};
      const said = { asked: (await card())?.title, ran: "", refused: `${last.title ?? ""} ${last.status ?? ""}: ${last.output ?? last.text ?? ""}` }[outcome];
      return { outcome, why: said ? ` (${said.replaceAll(/\s+/gu, " ").slice(0, 160)})` : "" };
    };
    // A turn in `from` with its first command running, and `to` picked then: what the host says of it. Null where
    // `from` doesn't run that command.
    const switched = async (from, to) => {
      const bot = await t.bot({ mode: from });
      // Codex's shell writes to the workspace unasked, so its first command needs no review there.
      const inside = t.backend === "codex" && from !== "read-only" ? " INSIDE" : "";
      const sent = t.send(bot.id, words(bot, "-HELD") + inside);
      const approving = t.answerCards(bot.id, "allow_once");
      let over = false;
      sent.done.then(() => (over = true));
      const started = () => existsSync(path.join(bot.cwd, "started"));
      await t.until(() => started() || over, `the first command in ${from}`, 200);
      approving.stop();
      if (!started()) {
        await spent(bot);
        return null;
      }
      const first = await cards(bot);
      await t.api("updateBot", { id: bot.id, mode: to });
      let says;
      await t.until(async () => {
        const state = await t.state(bot.id);
        if (state?.modeWaits) says = "waits";
        else if (state?.runningMode === to) says = "in effect";
        return says;
      }, `the host to say how ${to} goes`);
      return { bot, sent, says, first };
    };
    const base = {};
    const lines = [];
    for (const id of modes) {
      const bot = await t.bot({ mode: id });
      const { outcome, why } = await does(bot, t.send(bot.id, words(bot, "")));
      base[id] = outcome;
      await spent(bot);
      lines.push(`${id} ${outcome}${why}`);
    }
    // From the most careful mode that runs the first command to every one that does something else, and back.
    const home = modes.find((id) => base[id] === "asked") ?? modes.find((id) => base[id] === "ran");
    const others = modes.filter((id) => home && base[id] !== base[home]);
    const pairs = others.flatMap((id) => [[home, id], [id, home]]).concat(ALSO[t.backend] ?? []);
    const wrong = [];
    for (const [from, to] of pairs) {
      const turn = await switched(from, to);
      if (!turn) {
        lines.push(`${from} -> ${to} not tried: ${from} doesn't run the first command`);
        continue;
      }
      const { bot, sent, says, first } = turn;
      writeFileSync(path.join(bot.cwd, "go"), "");
      const { outcome, why } = await does(bot, sent, first);
      lines.push(`${from} -> ${to} ${says}: ${outcome}${why}`);
      const soon = NEXT_STEP[t.backend]?.includes(`${from} -> ${to}`);
      if (outcome !== base[says === "waits" && !soon ? from : to]) wrong.push(lines.at(-1));
      if (says !== "waits") {
        await spent(bot);
        continue;
      }
      // What later work in `to` does, and whether the model still hears of the held turn in it.
      const goesOn = async (how, bot, sent, first, since) => {
        const { outcome: then, why: reason } = await does(bot, sent, first);
        const knows = t.everyRequest().slice(since).some((r) => r.raw.includes(`${mark}-HELD`));
        lines.push(`${from} -> ${to} ${how}: ${then}${reason}${knows ? "" : ", with the work so far forgotten"}`);
        if (then !== base[to] || !knows) wrong.push(lines.at(-1));
      };
      rmSync(path.join(bot.cwd, "second.txt"), { force: true });
      const cardsBefore = await cards(bot);
      const before = t.everyRequest().length;
      await goesOn("next turn", bot, t.send(bot.id, words(bot, "")), cardsBefore.map(({ id }) => ({ id })), before);
      await spent(bot);
      const next = await switched(from, to);
      const stopped = t.everyRequest().length;
      await t.api("applyModeNow", { botId: next.bot.id });
      // A first command it runs again ends at once.
      writeFileSync(path.join(next.bot.cwd, "go"), "");
      await goesOn("applied now", next.bot, next.sent, next.first, stopped);
      await spent(next.bot);
    }
    if (wrong.length) throw new Error(`the turn didn't do what the host said of its mode: ${wrong.join("; ")} (all: ${lines.join("; ")})`);
    return lines.join("; ");
  },
};

/** pi-acp mirrors pi's thinking levels into ACP's older `modes` field (#1312): Pi's Permissions offer Codync's own Ask
 * me and Approve automatically, never a thinking level, and a bot in a mode that asks nothing (one Pi took over from
 * Claude Code or Codex) still gets its turn. */
const thinkingModes = {
  name: "thinking-modes",
  agents: ["pi"],
  model: () => ({ content: "ok" }),
  async run(t, mark) {
    const { modes = [] } = await t.api("agentModels", { backend: t.backend });
    const ids = modes.map((m) => m.id);
    if (!ids.includes("approveAll") || modes.some((m) => /thinking/iu.test(m.name ?? ""))) {
      throw new Error(`Pi's Permissions offer ${JSON.stringify(modes)}`);
    }
    const bot = await t.bot({ mode: "bypassPermissions" });
    const answer = await t.send(bot.id, `${mark}: hello`).done;
    completed(answer, await t.history(bot.id));
    return `Permissions: ${ids.join(", ")}; a bypassPermissions bot answered`;
  },
};

/** #762: an npm registry build (Pi's pi-acp) starts from the folder the host installed it in on its first start, never
 * through `npx`/`npm exec`, which asked the npm registry on every start. After the turn its bot's agent still runs. */
const npmBuild = {
  name: "npm-build",
  agents: ["pi"],
  model: () => ({ content: "ok" }),
  async run(t, mark) {
    const bot = await t.bot();
    const answer = await t.send(bot.id, `${mark}: hello`).done;
    completed(answer, await t.history(bot.id));
    const table = await processTable();
    const npx = table.filter((p) => /\bnpm exec\b.*pi-acp|[/\\]_npx[/\\].*pi-acp/u.test(p.command));
    if (npx.length) throw new Error(`pi-acp runs through npx: ${npx.map((p) => p.command.slice(0, 200)).join("; ")}`);
    const installed = /[/\\]agents[/\\]pi-acp[/\\][^/\\]+[/\\]node_modules[/\\]/u;
    const runs = table.find((p) => installed.test(p.command));
    if (!runs) throw new Error("no process runs pi-acp from <data>/agents/pi-acp/<version>/node_modules");
    return `${runs.command.slice(0, 160)}; answered in ${answer.elapsedSeconds.toFixed(1)} s`;
  },
};

/** Pi with its own MCP support off (`-builtin:mcp`, also what an extension that replaces it does): the servers Codync
 * registers go nowhere, and the chat says so once instead of leaving the bot to find out (#1313). */
const toolsMissing = {
  name: "tools-missing",
  agents: ["pi"],
  model: (request) => ({ content: `tools: ${(request.tools ?? []).filter((tool) => /^mcp__/u.test(tool.function.name)).length}` }),
  async run(t, mark) {
    const settings = path.join(t.home, ".pi/agent/settings.json");
    const before = readFileSync(settings, "utf8");
    writeFileSync(settings, JSON.stringify({ ...JSON.parse(before), extensions: ["-builtin:mcp"] }));
    try {
      const bot = await t.bot();
      const answers = [];
      for (const word of ["one", "two"]) answers.push(await t.send(bot.id, `${mark}: ${word}`).done);
      const entries = await t.history(bot.id);
      for (const answer of answers) completed(answer, entries);
      if (!answers.every((a) => /tools: 0/u.test(a.reply ?? ""))) throw new Error(`Pi still has Codync's tools: ${answers.map((a) => a.reply).join(" / ")}`);
      const notices = entries.filter((e) => e.kind === "notice").map((e) => e.data.text ?? "");
      const told = notices.filter((text) => /without Codync's tools/u.test(text));
      if (told.length !== 1) throw new Error(`Pi ran with none of Codync's tools, and ${told.length} notices say so: ${JSON.stringify(notices)}`);
      return told[0];
    } finally {
      writeFileSync(settings, before);
    }
  },
};

/** Codex's own question (`request_user_input`) waits on a choice card; the option the user presses is what the model
 * gets back, never an answer Codync made up. */
const question = {
  name: "question",
  agents: ["codex"],
  model: (request, { after }) => {
    const result = toolResult(after);
    if (result) return { content: `answered: ${textOf(result.content).trim().slice(0, 200)}` };
    return toolCall(request, /^request_user_input$/u, { questions: [{ id: "db", header: "Database", question: "Which database?",
      options: [{ label: "Postgres", description: "A server" }, { label: "SQLite", description: "A file" }] }] });
  },
  async run(t, mark) {
    const bot = await t.bot();
    const sent = t.send(bot.id, `${mark}: ask me which database to use`);
    let card;
    await t.until(async () => (card = (await t.history(bot.id)).find((e) => e.kind === "notice" && e.data.decision && e.data.status === "pending")), "the question's card");
    const choices = ["Postgres: A server", "SQLite: A file"];
    if (JSON.stringify(card.data.choices) !== JSON.stringify(choices)) throw new Error(`the card offers ${JSON.stringify(card.data.choices)}`);
    await t.api("respondDecision", { entryId: card.id, option: choices[1] });
    const answer = await sent.done;
    completed(answer, await t.history(bot.id));
    if (!/SQLite/u.test(answer.reply ?? "")) throw new Error(`the model didn't get the pick back: ${answer.reply}`);
    return "the card's pick reached Codex";
  },
};

/** A Codex bot that asks opens in Codex's own mode (Read-only in a folder Codex doesn't trust, its Default in one it
 * does), and one on Auto runs in Auto review: what Codex tells the model of its sandbox and reviewer says which. The
 * Permissions list has Codex's Default. */
const openingMode = {
  name: "opening-mode",
  agents: ["codex"],
  model: (request, { mark }) => {
    const told = JSON.stringify(request.messages);
    const sandbox = /`sandbox_mode` is `([a-z-]+)`/u.exec(told)?.[1];
    return { content: `${mark}: ${sandbox} ${/auto_review/u.test(told) ? "auto_review" : "user"}` };
  },
  async run(t, mark) {
    const { modes } = await t.api("agentModels", { backend: "codex", refresh: true });
    if (!modes.some((m) => m.id === "workspace" && m.name === "Default")) throw new Error(`no Default among ${JSON.stringify(modes)}`);
    const opened = async (mode, kind, trusted = false) => {
      const bot = await t.bot({ mode });
      if (trusted) appendFileSync(path.join(t.home, ".codex/config.toml"), `\n[projects.${JSON.stringify(bot.cwd)}]\ntrust_level = "trusted"\n`);
      const answer = await t.send(bot.id, `${mark}-${kind}: hello`).done;
      completed(answer);
      return answer.reply?.split(": ").at(-1);
    };
    const runs = { ask: await opened("ask", "ASK"), trusted: await opened("ask", "TRUSTED", true), auto: await opened("auto", "AUTO") };
    const wanted = { ask: "read-only user", trusted: "workspace-write user", auto: "workspace-write auto_review" };
    if (JSON.stringify(runs) !== JSON.stringify(wanted)) throw new Error(`opened in ${JSON.stringify(runs)}, not ${JSON.stringify(wanted)}`);
    return "Codex's own mode on Ask me, Auto review on Auto";
  },
};

/** `/compact`: Claude Code summarizes the conversation (`compact_boundary`), the chat says so, and the session goes
 * on (a row of claude-code.md); since the rebase the agent then reopens it in a new process (the `rebase` scenario). */
const compaction = {
  name: "compaction",
  agents: ["claude"],
  model: () => ({ content: "ok" }),
  async run(t, mark) {
    const bot = await t.bot();
    completed(await t.send(bot.id, `${mark}: remember the word kiwi`).done);
    const answer = await t.send(bot.id, "/compact").done;
    const entries = await t.history(bot.id);
    completed(answer, entries);
    if (!entries.some((e) => e.kind === "notice" && e.data.compaction)) throw new Error(`no compaction notice (${entries.map((e) => e.kind).join(", ")})`);
    await t.nextTurn(bot.id);
    return "compacted, and the next turn answered";
  },
};

// What the scripted model summarizes a chat as, and whether its agent was asked to.
const CHAT_SUMMARY = "UPSTREAM-CHAT-SUMMARY: the user said hello twice";
let compacting = false;
// Enough of a chat for an agent to have something to summarize.
const FOX = "The quick brown fox jumps over the lazy dog, again and again. ".repeat(70);

/** An agent's own compact command, whose summary takes the model a few seconds: its turn is over once the agent has
 * compacted, not before, so the message sent meanwhile is answered from the summary, and the chat says once that it was
 * summarized (`codync_agent::compaction`). Kimi Code itself answers before (a row of kimi-code.md). Not in agents that
 * don't take the scripted summary, or not of so short a chat (pi, OpenCode, Grok, Hermes), or list no such command. */
const compactCommand = {
  name: "compact-command",
  agents: ["claude", "codex", "copilot", "antigravity", "omp", "qwen", "kilo", "goose", "kimi"],
  model: async (request, { mark }) => {
    if (mark.endsWith("-BACK")) return { content: says(request, CHAT_SUMMARY) ? "from the summary" : "with no summary" };
    if (!compacting) return { content: FOX };
    // sleep-ok: the model's own time: an agent that answered before it has the summary is stopped by then.
    await sleep(5000);
    return { content: `<summary>${CHAT_SUMMARY}</summary>` };
  },
  async run(t, mark) {
    const bot = await t.bot();
    for (const turn of ["ONE", "TWO"]) completed(await t.send(bot.id, `${mark}-${turn}: hello. ${FOX}`).done);
    const command = t.backend === "qwen" ? "/compress" : "/compact";
    compacting = true;
    try {
      const compacted = t.send(bot.id, command);
      await t.inChat(bot.id, command);
      const answer = await t.send(bot.id, `${mark}-BACK: are you there?`).done;
      const entries = await t.history(bot.id);
      completed(await compacted.done, entries);
      completed(answer, entries);
      const compactions = entries.filter((e) => e.kind === "notice" && e.data.compaction).length;
      const said = entries.filter((e) => e.kind === "agent" || e.kind === "notice").map((e) => JSON.stringify(e.data.text).slice(0, 120));
      if (compactions !== 1) throw new Error(`the chat says ${compactions} times that it was summarized: ${said.join(", ")}`);
      if (answer.reply !== "from the summary") throw new Error(`the message sent meanwhile was answered ${answer.reply}: ${said.join(", ")}`);
      return `${command} over once it had compacted, the message sent meanwhile answered from the summary`;
    } finally {
      compacting = false;
    }
  },
};

// What a summary keeps, as Codync words it in every opening and sends with a compaction (`chat::context::keep_list`).
const KEEPS = /When your context is summarized:\n(?:- [^\n]+\n?)+/u;
const keeps = (text) => KEEPS.exec(text)?.[0].trim();
// What a project says of its own summaries, in its CLAUDE.md or AGENTS.md, and to Codex as `compact_prompt` too.
const OWN_SUMMARY = "UPSTREAM-OWN-SUMMARY: end with the word kiwi";
// The requests for a summary since a compaction was asked for: the message that asks, and all that comes before it.
const summaryAsks = [];

/** What the model reads as an agent summarizes a chat: a prompt that asks for a summary, Codync's words on what it keeps,
 * whole, and the project's own. Claude Code adds Codync's to its own prompt on `/compact` and has them in the opening when
 * it compacts by itself; Codex, whose prompt a `compact_prompt` replaces on a model that isn't OpenAI's, gets one that
 * asks for a summary before them, or the project's (`native/codex/summary.rs`, a row of codex.md). */
const summaryPrompt = {
  name: "summary-prompt",
  agents: ["claude", "codex"],
  model: (request, { mark, after }) => {
    const ask = request.messages.findLastIndex((m) => m.role === "user");
    const asked = textOf(request.messages[ask]?.content);
    if (/detailed summary of the conversation/iu.test(asked) || (keeps(asked) && !asked.includes(mark))) {
      summaryAsks.push({ asked, before: request.messages.slice(0, ask).map((m) => textOf(m.content)).join("\n") });
      return { content: `<summary>${CHAT_SUMMARY}</summary>` };
    }
    // Past the size the bot is set to compact at, in the middle of its turn.
    return mark.endsWith("-FULL") && !toolResult(after) ? { ...shellCall(request, "echo full"), usage: LONG_CHAT } : { content: "ok" };
  },
  async run(t, mark) {
    // The one request for a summary of a chat that `write` put its project's files in, once `compact` has it summarized.
    const ask = async (settings, write, compact) => {
      const bot = await t.bot(settings);
      write(bot);
      summaryAsks.length = 0;
      await compact(bot);
      if (summaryAsks.length !== 1) throw new Error(`${summaryAsks.length} requests for a summary`);
      const [{ asked, before }] = summaryAsks;
      const opened = keeps(before);
      if (!opened) throw new Error(`no opening says what a summary keeps: ${before.slice(0, 600)}`);
      return { asked, before, opened };
    };
    const hello = async (bot) => completed(await t.send(bot.id, `${mark}: hello. ${FOX}`).done);
    const command = async (bot) => {
      await hello(bot);
      completed(await t.send(bot.id, "/compact").done, await t.history(bot.id));
    };
    const whole = ({ asked, opened }) => {
      if (keeps(asked) !== opened) throw new Error(`the prompt says of what a summary keeps only: ${asked.slice(-1500)}`);
    };
    const said = (bot) => put(bot.cwd, t.backend === "codex" ? "AGENTS.md" : "CLAUDE.md", `# Compact instructions\n\n${OWN_SUMMARY}\n`);
    const holds = (how, { before }) => {
      if (!before.includes(OWN_SUMMARY)) throw new Error(`${how} doesn't hold the project's own instructions`);
    };
    if (t.backend === "codex") {
      const plain = await ask({}, said, command);
      whole(plain);
      holds("/compact", plain);
      if (!/summary of this conversation/u.test(plain.asked.split(plain.opened)[0])) throw new Error(`nothing asks for a summary: ${plain.asked.slice(0, 600)}`);
      const own = await ask({}, (bot) => {
        put(bot.cwd, ".codex/config.toml", `compact_prompt = ${JSON.stringify(OWN_SUMMARY)}\n`);
        appendFileSync(path.join(t.home, ".codex/config.toml"), `\n[projects.${JSON.stringify(bot.cwd)}]\ntrust_level = "trusted"\n`);
      }, command);
      if (own.asked !== `${OWN_SUMMARY}\n\n${own.opened}`) throw new Error(`the project's own prompt isn't the one before what a summary keeps: ${own.asked.slice(0, 600)}`);
      return "asked for a summary with all it keeps and the project's own instructions, the project's own way where it has one";
    }
    const typed = await ask({}, said, command);
    whole(typed);
    holds("/compact", typed);
    // Past this size Claude Code compacts by itself, before the turn's next request: all but the newest messages.
    const itself = await ask({ mode: "bypassPermissions", compaction: 100_000 }, said, async (bot) => {
      await hello(bot);
      completed(await t.send(bot.id, `${mark}-FULL: run the command`).done);
    });
    holds("its own compaction", itself);
    return "/compact and its own compaction hold all a summary keeps and the project's own instructions";
  },
};

/** A command the model sends to the background in a thread (whose Claude session reports such work): its task is
 * reported, and its end too (#774, a row of claude-code.md). */
const background = {
  name: "background",
  agents: ["claude"],
  model: (request, { after }) => (toolResult(after) ? { content: "started" } : shellCall(request, "perl -e \"select(undef, undef, undef, 4)\"; echo background-done", { run_in_background: true })),
  async run(t, mark) {
    const bot = await t.bot({ mode: "bypassPermissions" });
    await t.api("startThread", { botId: bot.id, text: `${mark}: run a command in the background` });
    const tasks = async () => ((await t.state(bot.id))?.work ?? []).flatMap((row) => row.background ?? []);
    let seen = [];
    await t.until(async () => (seen = await tasks()).length > 0, "the thread's background work reported");
    await t.until(async () => (await tasks()).length === 0, "the background work to end");
    return `${seen.map((task) => task.kind ?? task.name).join(", ")} reported, then ended`;
  },
};

/** The agent's slash commands reach the bot (Claude Code's `initialize` `commands`), a skill of the user's among them:
 * the check's home has one (`agents.mjs`). */
const commands = {
  name: "commands",
  agents: ["claude"],
  model: () => ({ content: "ok" }),
  async run(t, mark) {
    const bot = await t.bot();
    completed(await t.send(bot.id, `${mark}: hello`).done);
    return `${(await withSkill(t, bot.id)).length} commands`;
  },
};

/** The names of the bot's commands, once the check's skill is among them. */
async function withSkill(t, botId) {
  let names = [];
  await t.until(async () => (names = ((await t.state(botId))?.agentCommands ?? []).map((c) => c.name ?? c)).includes(SKILL), "the skill among the commands", 1000)
    .catch(() => {
      throw new Error(`no ${SKILL} skill among the bot's commands: ${names.join(", ")}`);
    });
  return names;
}

/** A Codex skill is among the bot's commands, and a message that opens with `/<skill>` reaches the model with the
 * skill's body (Codex reads no `/<name>` itself: `native/codex/skills.rs`). */
const skill = {
  name: "skill",
  agents: ["codex"],
  model: (request) => ({ content: request.messages.some((m) => textOf(m.content).includes(SKILL_WORD)) ? "skill read" : "no skill" }),
  async run(t, mark) {
    const bot = await t.bot();
    completed(await t.send(bot.id, `${mark}: hello`).done);
    await withSkill(t, bot.id);
    const answer = await t.send(bot.id, `/${SKILL} ${mark}: go`).done;
    completed(answer);
    if (answer.reply?.trim() !== "skill read") throw new Error(`a leading /${SKILL}: ${answer.reply}`);
    return "listed, and it reaches the model with its body";
  },
};

// What shows that the model got each thing the `project` scenario's project keeps for agents: a word of its
// instructions, and its skill's name (an agent with many skills lists them without what they are for).
const PROJECT_WORDS = { "its instructions": "codync-project-instructions", "its skill": "codync-project-skill" };

/** The project of the `project` scenario's bots, in the check's home: a file to read, instructions and a skill. */
function projectIn(home) {
  const folder = path.join(home, "project");
  const { "its instructions": instructions, "its skill": skill } = PROJECT_WORDS;
  put(folder, "notes.txt", "plain notes\n");
  for (const file of ["CLAUDE.md", "AGENTS.md"]) put(folder, file, `${instructions}\n`);
  for (const skills of [".claude/skills", ".agents/skills"]) put(folder, `${skills}/${skill}/SKILL.md`, `---\nname: ${skill}\ndescription: The project's own skill\n---\nSay ok.\n`);
  return folder;
}

/** A bot's project is its agent's to read without a card, and what the project keeps for agents reaches the model only
 * while the user has the bot use it. An agent that takes it from every folder it is given gets the folder then too, so
 * only Claude Code reads there whatever the answer (docs/features/bot-workspaces.md). */
const project = {
  name: "project",
  agents: ["claude", "antigravity", "opencode"],
  model: (request, { mark, prompt, after }) => doneWith(after) ?? readCall(request, prompt.match(new RegExp(`${mark}: read (\\S+)`, "u"))[1]),
  async run(t, mark) {
    const folder = projectIn(t.home);
    for (const [answer, on] of [["UNASKED", null], ["OFF", false], ["ON", true]]) {
      const bot = await t.bot({ projects: [folder] });
      if (on !== null) await t.api("setProjectSettings", { botId: bot.id, on });
      const cards = t.answerCards(bot.id, "allow_once");
      const done = await t.send(bot.id, `${mark}-${answer}: read ${path.join(folder, "notes.txt")}`).done;
      cards.stop();
      const entries = await t.history(bot.id);
      completed(done, entries);
      const sent = t.requests(`${mark}-${answer}`).map((r) => r.raw).join("\n");
      const got = Object.keys(PROJECT_WORDS).filter((what) => sent.includes(PROJECT_WORDS[what]));
      if (!sent || got.length !== (on ? 2 : 0)) throw new Error(`${answer}: of what the project keeps for agents, the model got ${got.join(" and ") || "nothing"}`);
      if (!on && t.backend !== "claude") continue;
      const read = entries.some((e) => e.kind === "tool" && e.data.status === "completed");
      const asked = await cards.done;
      if (!read || asked) throw new Error(`${answer}: the project's file was ${read ? "read" : "not read"} after ${asked} cards: ${done.reply}`);
    }
    return "its files read without a card, what it keeps for agents only while that is on";
  },
};

const finals = (entries) => entries.filter((e) => e.kind === "agent" && e.data.final).map((e) => e.data.text.trim());

/** The bot's chat shows `text`, said in a turn Claude Code began with no message from the host (#1329). */
async function showsOwnTurn(t, botId, text) {
  let shown = [];
  await t.until(async () => (shown = finals(await t.history(botId))).includes(text), "the agent's own turn in the chat", 500, 60).catch((e) => {
    throw new Error(`${e.message}: the chat shows ${JSON.stringify(shown)}`);
  });
  await t.idle(botId);
}

/** A command a bot's own chat left in the background ends: the turn Claude Code begins about it shows there. */
const ownTurn = {
  name: "own-turn",
  agents: ["claude"],
  model: (request, { after }) => {
    if (after.some((m) => m.role === "user" && textOf(m.content).includes("task-notification"))) return { content: "woken by its own work" };
    // sleep-ok: the command under test: it must still run when the turn that started it ends.
    return toolResult(after) ? { content: "started" } : shellCall(request, "sleep 4; echo background-done", { run_in_background: true });
  },
  async run(t, mark) {
    const bot = await t.bot({ mode: "bypassPermissions" });
    completed(await t.send(bot.id, `${mark}: run a command in the background`).done);
    await showsOwnTurn(t, bot.id, "woken by its own work");
    return "the turn Claude Code began about its background work shows";
  },
};

// What the model is told of the wait only by the summary the scripted model gives of it.
const WAIT_SUMMARY = "UPSTREAM-WAIT-SUMMARY: a command runs in the background";
// A long chat, whose provider keeps it in its cache for an hour.
const LONG_CHAT = { input_tokens: 12, output_tokens: 3, cache_creation_input_tokens: 150_000, cache_creation: { ephemeral_1h_input_tokens: 150_000 } };

/** A long chat left for an hour while a command of its still runs is compacted beside it: Claude Code goes on and so
 * does the command, the message its user comes back with is answered from the summary, and so is the command's end
 * (`agent/bot/in_place.rs`, claude-code/background-work.md). */
const compactBeside = {
  name: "compact-beside",
  agents: ["claude"],
  model: (request, { mark, after }) => {
    if (/detailed summary of the conversation/iu.test(textOf(request.messages.findLast((m) => m.role === "user")?.content))) {
      return { content: `<summary>${WAIT_SUMMARY}</summary>` };
    }
    const told = says(request, WAIT_SUMMARY) ? "from the summary" : "with no summary";
    if (after.some((m) => m.role === "user" && textOf(m.content).includes("task-notification"))) return { content: `woken ${told}` };
    if (mark.endsWith("-BACK")) return { content: `answered ${told}` };
    if (toolResult(after)) return { content: "started", usage: LONG_CHAT };
    // sleep-ok: the command under test: it runs until the scenario lets it end.
    return { ...shellCall(request, "until [ -e end ]; do sleep 0.2; done; echo background-done", { run_in_background: true }), usage: LONG_CHAT };
  },
  async run(t, mark) {
    // The host leaves a session alone for a minute after its last turn before it compacts beside its work: here a second.
    await t.restartHost({ CODYNC_OWN_TURN_WAIT_SECS: "1" });
    try {
      const bot = await t.bot({ mode: "bypassPermissions" });
      completed(await t.send(bot.id, `${mark}: run a command in the background`).done);
      await t.idle(bot.id);
      t.leftAlone(bot.id, 60);
      const answer = await t.send(bot.id, `${mark}-BACK: how far is it?`).done;
      const entries = await t.history(bot.id);
      completed(answer, entries);
      const compactions = entries.filter((e) => e.kind === "notice" && e.data.compaction).length;
      if (compactions !== 1) throw new Error(`${compactions} compactions before the message`);
      if (answer.reply !== "answered from the summary") throw new Error(`the message was ${answer.reply}`);
      writeFileSync(path.join(bot.cwd, "end"), "");
      await showsOwnTurn(t, bot.id, "woken from the summary");
      return "compacted while the command ran on, whose end woke the compacted session";
    } finally {
      await t.restartHost();
    }
  },
};

/** The session in a `ListAgents` answer that started last, as `<name> [<id>]`: each row reads `<name> [<id>]  ·  …  ·
 * started <n>s ago`, and two sessions can have one name, which Claude Code then refuses (an id alone is no name). */
function newestPeer(listing) {
  const rows = [...listing.slice(listing.indexOf("Peer sessions")).matchAll(/^\s*(\S+ \[\w+\]).*started (\d+)s ago/gmu)];
  return rows.sort((a, b) => a[2] - b[2])[0]?.[1];
}

/** Two bots allowed Claude Code's own session messaging: the turn one's `SendMessage` wakes in the other shows there. */
const peer = {
  name: "peer",
  agents: ["claude"],
  model: (request, { mark, after }) => {
    if (mark.endsWith("-WOKEN")) return { content: "woken by another session" };
    if (mark.endsWith("-FIRST")) return { content: "ready" };
    const results = after.filter((m) => m.role === "tool").map((m) => textOf(m.content));
    const listing = results.find((r) => r.includes("Peer sessions"));
    // Claude Code lists either of them only once its ToolSearch loaded it.
    const loaded = has(request, "ListAgents") && has(request, "SendMessage");
    if (!loaded && !results.length) return toolCall(request, /^ToolSearch$/u, { query: "select:ListAgents,SendMessage" });
    if (!listing && results.length < 2) return toolCall(request, /^ListAgents$/u, {});
    const to = listing && newestPeer(listing);
    if (!to || results.at(-1) !== listing) return { content: `sent: ${JSON.stringify(results)}`.slice(0, 2000) };
    const schema = request.tools.find((x) => x.function.name === "SendMessage")?.function.parameters;
    return toolCall(request, /^SendMessage$/u, { to, message: `${mark}-WOKEN: wake up`, ...("summary" in (schema?.properties ?? {}) ? { summary: "wake up" } : {}) });
  },
  async run(t, mark) {
    const sender = await t.bot({ agentMessaging: true });
    completed(await t.send(sender.id, `${mark}-FIRST: hello`).done);
    const woken = await t.bot({ agentMessaging: true });
    completed(await t.send(woken.id, `${mark}-FIRST: hello`).done);
    const approving = t.answerCards(sender.id, "allow_once");
    const answer = await t.send(sender.id, `${mark}: message the other session`).done;
    approving.stop();
    completed(answer);
    await showsOwnTurn(t, woken.id, "woken by another session").catch((e) => {
      throw new Error(`${e.message}; the sender: ${answer.reply}`);
    });
    return "the turn another session woke shows";
  },
};

/** Whether the turn called the tool `name` already. */
const called = (after, name) => after.some((m) => (m.tool_calls ?? []).some((c) => (c.function?.name ?? c.name).endsWith(name)));

/** A call of Codync's chat tool `tool`, loaded first where the agent lists it only once searched for. */
function chatCall(request, after, tool, args) {
  const listed = (request.tools ?? []).some((x) => x.function.name.endsWith(tool));
  if (!listed && has(request, "ToolSearch") && !called(after, "ToolSearch")) {
    return toolCall(request, /^ToolSearch$/u, { query: `select:mcp__chat__${tool}` });
  }
  return mcpCall(request, "chat", tool, args);
}

/** What a scenario's model says once a talk or a task of its bot has something to tell: the bot's fork, which reads
 * `came`, hands `word` on as a conclusion, and the chat, woken by that record, says it. Null for any other turn. */
function broughtHome(request, { prompt, after }, { came, mark, word }) {
  if (prompt.includes("<record ")) {
    // The host hands on the other side's own words when the fork concluded nothing: those bring no word home here.
    return { content: prompt.includes(`${mark}-RECORD: the word is ${word}`) ? `home: ${word}` : "home without the fork's conclusion" };
  }
  if (!prompt.includes(came)) return null;
  if (called(after, "report_conclusion")) return { content: "(pass)" };
  if (!prompt.includes(word)) return { content: "the fork never read the word" };
  return chatCall(request, after, "report_conclusion", { topic: "The word", text: `${mark}-RECORD: the word is ${word}`, now: true });
}

/** Waits until the chat of `bot` says the word that came home: in the bot's own words, never as `came`, the other's. */
async function saidAtHome(t, bot, word, came) {
  // An agent that asks before Codync's own tools (Codex) asks on the talk's page for what its fork calls there.
  const allowing = new Map();
  const told = async () => {
    const chat = await t.history(bot.id);
    for (const page of chat.map((e) => e.data.conversation?.id)) {
      if (page && !allowing.has(page)) allowing.set(page, t.answerCards(page, "allow_once"));
    }
    return finals(chat).includes(`home: ${word}`);
  };
  await t.until(told, "the chat to say what came back", 500, 120).catch(async (e) => {
    // The talk itself is on a page of its own, which its capsule in the chat names.
    const chat = await t.history(bot.id);
    const pages = chat.map((x) => x.data.conversation?.id).filter(Boolean);
    const seen = (await Promise.all(pages.map(t.history))).flat().concat(chat);
    const lines = seen.map((x) => `${x.kind}${x.data.status ? ` (${x.data.status})` : ""}: ${JSON.stringify(x.data.text || x.data.title || "").slice(0, 200)}`);
    throw new Error(`${e.message}: ${lines.join(" | ")}`);
  }).finally(() => allowing.forEach((cards) => cards.stop()));
  const raw = (await t.history(bot.id)).filter((e) => e.kind === "agent" && String(e.data.text).includes(came));
  if (raw.length) throw new Error(`what came back stands in the chat as it came: ${JSON.stringify(raw[0].data.text)}`);
}

// The words only the other bot, and only the thread, answers with.
const BOT_WORD = "UPSTREAM-BOT-WORD";
const THREAD_WORD = "UPSTREAM-THREAD-WORD";

/** One bot asks another with `send_message`: the answer is read by the bot's fork, whose conclusion the chat then says
 * ([conversations](../../docs/features/conversations.md)). */
const askBot = {
  name: "ask-bot",
  agents: ["claude", "codex"],
  model: (request, turn) => {
    const mark = markOf("ask-bot");
    const home = broughtHome(request, turn, { came: "<bot_reply", mark, word: BOT_WORD });
    if (home) return home;
    if (turn.mark === `${mark}-ASKED`) return { content: `Answer: ${BOT_WORD}` };
    if (called(turn.after, "send_message")) return { content: "asked" };
    const to = turn.prompt.match(/bot:[0-9a-f-]{36}/u)?.[0];
    return chatCall(request, turn.after, "send_message", { to, text: `${mark}-ASKED: which word do you keep?` });
  },
  async run(t, mark) {
    const asked = await t.bot({ name: "Keeper" });
    const bot = await t.bot({ name: "Asker" });
    const approving = t.answerCards(bot.id, "allow_once");
    completed(await t.send(bot.id, `${mark}: ask bot:${asked.id} for its word`).done);
    await saidAtHome(t, bot, BOT_WORD, `Answer: ${BOT_WORD}`).finally(() => approving.stop());
    if (finals(await t.history(asked.id)).length) throw new Error("the question stands in the asked bot's own chat");
    return "the answer came home as a conclusion";
  },
};

/** The chat hands work to a thread with `add_task`: the thread does it, and its report comes back the same way. */
const handOver = {
  name: "hand-over",
  agents: ["claude", "codex"],
  model: (request, turn) => {
    const mark = markOf("hand-over");
    const home = broughtHome(request, turn, { came: "<task_report", mark, word: THREAD_WORD });
    if (home) return home;
    // The brief stands before the words of the user it came from, which hold the chat's own mark.
    if (turn.prompt.includes(`${mark}-WORK`)) return { content: `${mark}-REPORT: ${THREAD_WORD}` };
    if (called(turn.after, "add_task")) return { content: "under way" };
    return chatCall(request, turn.after, "add_task", { title: "Find the word", brief: `${mark}-WORK: find the word and report it` });
  },
  async run(t, mark) {
    const bot = await t.bot();
    const approving = t.answerCards(bot.id, "allow_once");
    completed(await t.send(bot.id, `${mark}: have a thread find the word`).done);
    await saidAtHome(t, bot, THREAD_WORD, `${mark}-REPORT`).finally(() => approving.stop());
    return "the thread's report came home as a conclusion";
  },
};

/** Two replies on a voice call in Speech mode, streamed in pieces: each stays the call's, so none shows in the chat
 * (#1324: a reply lost its call once its text was saved again). */
const call = {
  name: "call",
  latency: { latency: 250, chunkSize: 6 },
  model: () => ({ content: "Spoken on the call, streamed in several pieces." }),
  async run(t, mark) {
    const bot = await t.bot();
    const id = `call-${bot.id}`;
    await t.api("startCall", { botId: bot.id, callId: id, mode: "device" });
    const replies = async () => (await t.history(bot.id)).filter((e) => e.kind === "agent").map((e) => e.data);
    for (const n of [1, 2]) {
      await t.api("send", { botId: bot.id, text: `${mark}: said on the call, ${n}`, call: id, clientNonce: `${id}-${n}` });
      await t.until(async () => (await replies()).filter((d) => d.final).length >= n, "the reply to the call");
    }
    await t.api("endCall", { botId: bot.id, callId: id, seconds: 5 });
    const leaked = (await replies()).filter((d) => d.call !== id);
    if (leaked.length) throw new Error(`replies to the call show in the chat: ${JSON.stringify(leaked)}`);
    return "both replies are the call's";
  },
};

/** Codex's own approval of a user's MCP tool (`default_tools_approval_mode = "prompt"`) waits on a card: allowed, the
 * tool runs; refused, the model hears so (#822: Codex took it as refused before any card showed). */
const mcpApproval = {
  name: "mcp-approval",
  agents: ["codex"],
  model: (request, { after }) => doneWith(after) ?? toolCall(request, /demo_echo$/u, { text: "hello" }),
  async run(t, mark) {
    for (const [kind, expected] of [["allow_once", /echoed hello/u], ["reject_once", /reject|declin|denied/iu]]) {
      const bot = await t.bot();
      const approving = t.answerCards(bot.id, kind);
      const answer = await t.send(bot.id, `${mark}: echo hello`).done;
      approving.stop();
      const entries = await t.history(bot.id);
      const cards = entries.filter((e) => e.kind === "permission").map((e) => e.data);
      const pressed = cards[0]?.options.find((o) => o.optionId === cards[0].selected)?.kind;
      // Codex refusing the call before any card shows fails here, as does a card that went without the user's answer.
      if (cards.length !== 1 || pressed !== kind || (await approving.done) !== 1) {
        const calls = entries.filter((e) => e.kind === "tool").map((e) => `${e.data.title} ${e.data.status}: ${e.data.output}`);
        throw new Error(`${kind}: ${cards.length} cards, pressed ${pressed}; the model heard ${answer.reply}; calls: ${JSON.stringify(calls)}`.slice(0, 900));
      }
      completed(answer, entries);
      if (!expected.test(answer.reply ?? "")) throw new Error(`${kind}: the model heard ${answer.reply}`);
    }
    return "Codex's own approval waited on a card, allowed and refused";
  },
};

/** OpenCode's Code Mode: each call a script makes asks by itself, on the script's own call (a row of opencode.md). Every
 * card is about one of them, says which or that OpenCode doesn't, and its answer counts for that call alone: *Always
 * allow* of an MCP tool still asks before the shell command after it. With `full_codemode` on, for its own tools too. */
const SCRIPTS = {
  // Settled, so a refused call doesn't end the script.
  PAIR: 'const all = await Promise.allSettled([tools.demo.demo_echo({ text: "first" }), tools.demo.demo_echo({ text: "second" })]);\nreturn all.map((one) => one.value ?? "refused");',
  FILES: 'await tools.write({ path: "made.txt", content: "made" });\nawait tools.edit({ path: "notes.txt", oldString: "alpha", newString: "beta" });\nreturn "changed";',
  ALWAYS: 'await tools.demo.demo_echo({ text: "first" });\nawait tools.shell({ command: "printf two > two.txt" });\nreturn await tools.demo.demo_echo({ text: "third" });',
};
const scriptApproval = {
  name: "script-approval",
  agents: ["opencode"],
  model: (request, { mark, after }) => doneWith(after) ?? toolCall(request, /^execute$/u, { code: SCRIPTS[mark.split("-").at(-1)] }),
  async run(t, mark) {
    const config = openCodeConfig(t.url, { ask: ["edit", "demo_*"], demo: t.home });
    /** The script's cards, answered one after another with `kinds`; its reply and the bot's folder. */
    const answered = async (script, kinds) => {
      const bot = await t.bot();
      writeFileSync(path.join(bot.cwd, "notes.txt"), "alpha\n");
      // The MCP servers are up once a turn has run.
      completed(await t.send(bot.id, "CODYNC-WARM: hello").done);
      const sent = t.send(bot.id, `${mark}-${script}: run the script`);
      const cards = [];
      for (const kind of kinds) {
        let card;
        await t.until(async () => (card = (await t.history(bot.id)).find((e) => e.kind === "permission" && e.data.status === "pending" && !cards.some((c) => c.id === e.id))), `card ${cards.length + 1} of ${script}`);
        cards.push(card);
        await t.api("respondPermission", { entryId: card.id, optionId: card.data.options.find((o) => o.kind === kind).optionId });
      }
      const answer = await sent.done;
      const entries = await t.history(bot.id);
      completed(answer, entries);
      const pressed = entries.filter((e) => e.kind === "permission" && e.data.status === "answered").length;
      if (pressed !== kinds.length) throw new Error(`${script}: ${pressed} answered cards, not ${kinds.length}`);
      return { cards: cards.map((c) => c.data), reply: answer.reply ?? "", cwd: bot.cwd };
    };
    /** How `card` says which call of `script` it is about: its `input`, or that OpenCode doesn't say. */
    const says = (card, script, input) => {
      if (card.note && card.arguments?.code === SCRIPTS[script]) return "unsaid";
      const shown = JSON.stringify([card.command, card.arguments]);
      if (!card.note && shown.includes(input) && !card.arguments?.code) return "said";
      throw new Error(`a card of ${script} neither says ${input} nor that it isn't said: ${JSON.stringify(card)}`.slice(0, 900));
    };
    const pair = async () => {
      const { cards, reply } = await answered("PAIR", ["allow_once", "reject_once"]);
      if (!reply.includes('["echoed first","refused"]')) throw new Error(`allowed the first, refused the second: ${reply}`);
      return [says(cards[0], "PAIR", "first"), says(cards[1], "PAIR", "second")];
    };
    try {
      await t.restartHost({ OPENCODE_CONFIG_CONTENT: config });
      const today = await pair();
      await t.restartHost({ OPENCODE_CONFIG_CONTENT: config, OPENCODE_FLAGS: "full_codemode" });
      const full = await pair();
      const files = await answered("FILES", ["allow_once", "allow_once"]);
      const changed = files.cards.map((card) => card.diffs.map((diff) => path.basename(diff.path)).join());
      if (changed.join() !== "made.txt,notes.txt" || files.cards.some((card) => card.note)) throw new Error(`the changes on the cards: ${JSON.stringify(files.cards)}`.slice(0, 900));
      const always = await answered("ALWAYS", ["allow_always", "reject_once"]).catch((e) => e);
      if (always instanceof Error) throw new Error(`Always allow of the MCP tool let the command after it run unasked, or stopped it: ${always.message}`);
      if (existsSync(path.join(always.cwd, "two.txt"))) throw new Error("the refused command ran");
      const command = says(always.cards[1], "ALWAYS", "printf two");
      return `MCP calls ${today}, with full_codemode ${full}; its command ${command}, its changes shown`;
    } finally {
      await t.restartHost();
    }
  },
};

/** On a test's host Codex gets the MCP servers Codync sends alone (`own_servers.rs`): the model is offered none of its
 * config's, and it starts, though one left out is in a file it doesn't load (a folder above the bot's). */
const testHost = {
  name: "test-host",
  agents: ["codex"],
  model: (request) => ({ content: (request.tools ?? []).map((tool) => tool.function.name).join(" ") }),
  async run(t, mark) {
    await t.restartHost({ CODYNC_USER_MCP_SERVERS: "off" });
    try {
      const bot = await t.bot();
      const above = path.join(path.dirname(bot.cwd), ".codex");
      mkdirSync(above);
      writeFileSync(path.join(above, "config.toml"), '[mcp_servers.above]\ncommand = "above"\n');
      const first = await t.send(bot.id, "CODYNC-WARM: hello").done;
      completed(first, await t.history(bot.id));
      const { reply } = await t.send(bot.id, `${mark}: which tools do you have?`).done;
      if (!/read_memory/u.test(reply ?? "")) throw new Error(`none of Codync's tools among ${reply}`);
      if (/demo_echo/u.test(reply)) throw new Error(`the config's own server is on: ${reply}`);
      return "Codync's servers alone";
    } finally {
      await t.restartHost();
    }
  },
};

/** Instructions of many lines, longer than any Windows command line (32,767 characters), reach the model whole: Claude
 * Code reads them from a file (`native/claude/launch_files.rs`), as `claude.cmd` takes no argument with a line break. */
const instructions = {
  name: "instructions",
  agents: ["claude"],
  model: () => ({ content: "ok" }),
  async run(t, mark) {
    const lines = Array.from({ length: 900 }, (_, n) => `Rule ${n}: answer "briefly", at 100% & with <care>.`);
    const description = lines.join("\n");
    const bot = await t.bot({ description });
    completed(await t.send(bot.id, `${mark}: hello`).done, await t.history(bot.id));
    const sent = t.requests(mark).map((r) => r.raw).join("\n");
    const missing = lines.filter((line) => !sent.includes(JSON.stringify(line).slice(1, -1)));
    if (missing.length) throw new Error(`${missing.length} of ${lines.length} lines never reached the model, the first: ${missing[0]}`);
    return `${description.length} characters in ${lines.length} lines`;
  },
};

/** Codex's models cite web pages with markers of their own, which no message shows: not the reply, streamed in pieces,
 * nor what they send through Codync's `send_message` (`native/codex/citations.rs`, a row of codex.md). */
const MARKED = "Fact one.\u{e200}cite\u{e202}turn968886319view0\u{e202}turn1search2\u{e201} Fact two.";
const citations = {
  name: "citations",
  agents: ["codex"],
  latency: { latency: 100, chunkSize: 5 },
  model: (request, { mark, after }) => {
    if (!mark.endsWith("-SENT")) return { content: MARKED };
    return toolResult(after) ? { content: "sent" } : mcpCall(request, "chat", "send_message", { to: "user", text: MARKED });
  },
  async run(t, mark) {
    for (const how of ["WRITTEN", "SENT"]) {
      const bot = await t.bot();
      const approving = t.answerCards(bot.id, "allow_once");
      const answer = await t.send(bot.id, `${mark}-${how}: cite`).done;
      approving.stop();
      const entries = await t.history(bot.id);
      completed(answer, entries);
      const shown = entries.filter((e) => e.kind === "agent" && e.data.final).map((e) => e.data.text);
      if (shown.length !== 1 || shown[0] !== "Fact one. Fact two.") throw new Error(`${how}: the chat shows ${JSON.stringify(shown)}`);
    }
    return "no marker in a reply or a sent message";
  },
};

const PARTIAL = "The first half of the answer.";
const WHOLE = "The whole answer, at last.";

/** An Anthropic endpoint that breaks its first streamed reply off with a server error, once a block of it has ended (so
 * Claude Code has shown it, and reports the cut instead of asking again), and answers every later one after `delay` ms. */
async function brokenOnceProvider(delay) {
  const seen = [];
  const error = { type: "error", error: { type: "api_error", message: "Internal server error" } };
  const usage = { input_tokens: 10, output_tokens: 1 };
  const reply = (text, ...end) => [
    { type: "message_start", message: { id: `msg_${seen.length}`, type: "message", role: "assistant", model: "claude", content: [], stop_reason: null, stop_sequence: null, usage } },
    { type: "content_block_start", index: 0, content_block: { type: "text", text: "" } },
    { type: "content_block_delta", index: 0, delta: { type: "text_delta", text } },
    { type: "content_block_stop", index: 0 },
    ...end,
  ];
  let broke = false;
  const server = createServer(async (request, response) => {
    let body = "";
    for await (const chunk of request) body += chunk;
    const streams = body.includes('"stream":true');
    seen.push(`${request.url} ${streams ? "stream" : "whole"}`);
    if (!streams) return response.writeHead(500, { "content-type": "application/json" }).end(JSON.stringify(error));
    const events = broke
      ? reply(WHOLE, { type: "message_delta", delta: { stop_reason: "end_turn", stop_sequence: null }, usage }, { type: "message_stop" })
      : reply(PARTIAL, { type: "content_block_start", index: 1, content_block: { type: "text", text: "" } }, error);
    const wait = broke ? delay : 0;
    broke = true;
    // sleep-ok: the provider takes that long to answer, so the check can see the new turn run.
    await sleep(wait);
    response.writeHead(200, { "content-type": "text/event-stream" });
    response.end(events.map((event) => `event: ${event.type}\ndata: ${JSON.stringify(event)}\n\n`).join(""));
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  return { url: `http://127.0.0.1:${server.address().port}`, seen, close: () => server.close() };
}

/** The provider fails partway through a reply (#1592): Claude Code ends the turn with "API Error: Server error
 * mid-response". In a thread, the partial reply stays, the error is a line of its own, no clock runs until Codync sends
 * the message again, and that turn's clock starts with it, not with the task. */
const midResponse = {
  name: "mid-response",
  agents: ["claude"],
  model: () => ({ content: "ok" }),
  async run(t, mark) {
    const provider = await brokenOnceProvider(8000);
    try {
      await t.restartHost({ ANTHROPIC_BASE_URL: provider.url });
      const bot = await t.bot();
      const { taskId } = await t.api("startThread", { botId: bot.id, text: `${mark}: write a long answer` });
      let task;
      const row = async () => (task = (await t.state(bot.id))?.work?.find((one) => one.id === taskId));
      const said = async () => {
        const { entries } = await t.api("threadEntries", { botId: bot.id, threadId: task.thread });
        return entries.map((e) => [e.kind, e.data.style ?? e.data.final ?? null, textOf(e.data.text).slice(0, 200)]);
      };
      const reach = async (what, check) =>
        t.until(async () => check(await row()), what, 500, 180).catch(async (error) => {
          const now = [task?.status, task?.activity, task?.phase, task?.activeSince];
          throw new Error(`${error.message}: ${JSON.stringify(now)} ${JSON.stringify(await said())} ${JSON.stringify(provider.seen)}`);
        });

      // Not "until it waits": the host sends a waiting message at once when its look at the sign-ins ends (each start
      // has one), so the wait can be over before a poll sees it.
      let failure;
      await reach("a line that says what failed", async (now) => {
        if (!now?.thread) return false;
        const { entries } = await t.api("threadEntries", { botId: bot.id, threadId: now.thread });
        failure = entries.find((e) => e.kind === "notice" && e.data.style === "error" && textOf(e.data.text).includes("mid-response"));
        return failure;
      });
      const entries = await said();
      if (!entries.some(([kind, , text]) => kind === "agent" && text === PARTIAL)) throw new Error(`the partial reply is gone: ${JSON.stringify(entries)}`);

      await reach("the new turn's own clock", (now) => {
        if (now?.phase === "awaiting" && now.activeSince) throw new Error(`its working line runs on while it waits (since ${now.activeSince})`);
        return now?.activeSince >= failure.createdAt;
      });
      await reach("the thread's task to end", (now) => now?.endedAt);
      if (task.status !== "done") throw new Error(`the task ended ${task.status} (${task.result}): ${JSON.stringify(await said())}`);
      return `failed partway, went out again, and answered on a clock of its own: ${task.result}`;
    } finally {
      provider.close();
      await t.restartHost();
    }
  },
};

/** A usage limit from the provider: the turn fails, and the chat names it a usage limit (`fallback/reason.rs`, a row
 * of claude-code.md). Last: the agent rests after it. */
const limit = {
  name: "limit",
  agents: ["claude"],
  model: () => ({ error: { type: "rate_limit_error", message: "You've hit your usage limit · resets 5pm" }, status: 429 }),
  async run(t, mark) {
    const bot = await t.bot();
    const answer = await t.send(bot.id, `${mark}: hello`).done;
    const entries = await t.history(bot.id);
    if (answer.status === "completed") throw new Error("the turn completed through a usage limit");
    const said = entries.filter((e) => e.kind === "notice").map((e) => e.data.text ?? "").join(" / ");
    if (!/usage limit/u.test(said)) throw new Error(`the chat didn't name the usage limit: ${said}`);
    return said.slice(0, 120);
  },
};

// How Google words a used-up Antigravity quota, with the reset it names (#552, #1297).
const QUOTA_RESET = { text: "3h50m12s", ms: (3 * 3600 + 50 * 60 + 12) * 1000 };
const QUOTA_MESSAGE = `Individual quota reached. Please upgrade your subscription to increase your limits. Resets in ${QUOTA_RESET.text}.`;

/** Antigravity's quota runs out: it writes the limit as ordinary text and ends the turn as if it were done (a row of
 * antigravity.md), so the host has to see it for the bot's fallback, Gemini CLI on the same mock, to answer instead.
 * Antigravity then rests until the reset Google named, and the warning is in no reply. Near the end of the list: Antigravity rests after it. */
const limitFallback = {
  name: "limit-fallback",
  agents: ["antigravity"],
  // Only Antigravity offers the model its `call_mcp_tool`: the fallback's request, with the same mark, is answered.
  model: (request) => (has(request, "call_mcp_tool") || has(request, "run_command") ? { error: { type: "RESOURCE_EXHAUSTED", message: QUOTA_MESSAGE }, status: 429 } : { content: "fallback-ok" }),
  async run(t, mark) {
    const bot = await t.bot({ fallbacks: [{ backend: "gemini" }] });
    const sentAt = Date.now();
    const answer = await t.send(bot.id, `${mark}: hello`).done;
    const entries = await t.history(bot.id);
    completed(answer, entries);
    const moved = entries.map((e) => e.data.agentSwitch).find(Boolean);
    if (!moved) throw new Error(`the bot stayed on Antigravity: ${answer.reply}`);
    if (moved.to !== "gemini" || moved.reason !== "usageLimit") throw new Error(`the bot moved for another reason: ${JSON.stringify(moved)}`);
    const wait = moved.resetsAt - sentAt;
    if (!(Math.abs(wait - QUOTA_RESET.ms) < 10 * 60_000)) throw new Error(`Antigravity rests ${Math.round(wait / 60_000)} min, not the ${QUOTA_RESET.text} Google named`);
    if (!/fallback-ok/u.test(answer.reply ?? "")) throw new Error(`the fallback's answer is missing: ${answer.reply}`);
    if (entries.some((e) => e.kind === "agent" && /quota reached/iu.test(textOf(e.data.text)))) throw new Error("the quota warning was shown as a reply");
    return `moved to ${moved.to} (${moved.reason}), Antigravity rests ${Math.round(wait / 60_000)} min`;
  },
};

// The agents that tell how long the provider keeps what a turn wrote to its prompt cache, and in which field.
const { agents: CACHES } = JSON.parse(readFileSync(new URL("../../host/crates/memory/src/prompt_caches.json", import.meta.url), "utf8"));
const TELLS_CACHE_TIME = CACHES.filter((agent) => agent.reports).map((agent) => agent.id);

/** A turn writes its prompt to an hour's cache, as the provider's answer says: the agent passes that on, the chat's
 * recommended time to compact goes by it, and its reason names the agent. Copilot says it only of Anthropic's answers. */
const cacheTime = {
  name: "cache-time",
  agents: TELLS_CACHE_TIME,
  model: () => ({ content: "ok", usage: { input_tokens: 12, output_tokens: 3, cache_creation_input_tokens: 6000, cache_creation: { ephemeral_1h_input_tokens: 6000 } } }),
  async run(t, mark) {
    const bot = await t.bot(t.backend === "copilot" ? { command: copilotOnAnthropic(t.url) } : {});
    completed(await t.send(bot.id, `${mark}: hello`).done);
    await t.idle(bot.id);
    const { text, reason } = (await t.state(bot.id)).idleCompactionAdvice.time;
    if (!/ reports that this chat's cache lasts 1 hour\.$/u.test(reason)) throw new Error(`the agent's word on its cache didn't reach the chat: ${text}, ${reason}`);
    return `${text}: ${reason}`;
  },
};

/** A usage reading of an agent with no plan login (the check's mock key): `/usage`, `agy usage` and Grok's quota request
 * find nothing to read, which is a skipped reading, never a failed one (`usage_read_failed`). The failures are looked
 * for in the host's whole log: a reading made before this one (a bot's first poll) may be what this refresh gives back
 * from a reader's cache, without a report of its own. Not on Copilot: its reader never reaches the quota request in the
 * check, so a pass would check nothing; the unit tests cover its refusal (`copilot_quota_server.py`). The passed detail
 * keeps the reader's log lines, which name what the agent answered. */
const usage = {
  name: "usage",
  agents: ["antigravity", "grok"],
  model: () => ({ content: "ok" }),
  async run(t) {
    const from = t.log().length;
    await t.bot();
    await t.api("setUsageShown", { id: t.backend, shown: true });
    await t.api("usage", { refresh: true });
    // The host's lines from `start` on, without their colors.
    const lines = (start = 0) =>
      t.log().slice(start)
        // eslint-disable-next-line no-control-regex -- the escape that starts a terminal color
        .replace(/\u001b\[[0-9;]*m/gu, "").split("\n").filter((line) => /usage|quota|billing|agy /iu.test(line));
    const ended = `agent="${t.backend}"`;
    await t.until(async () => lines(from).some((line) => line.includes("usage reading ended") && line.includes(ended)), "the usage reading to end", 1000, 120);
    // A reader reports under its own name: Antigravity's registry build reads as `antigravity-acp` (acp_read.rs).
    const reader = new RegExp(`agent="${t.backend}(-acp)?"`, "u");
    const failed = lines().filter((line) => line.includes("couldn't read the agent's usage") && reader.test(line));
    if (failed.length) throw new Error(`a reading with no plan login counted as failed:\n${failed.join("\n")}`);
    return lines(from).map((line) => line.replace(/^\S+\s+\w+\s+/u, "")).join(" | ").slice(0, 1500);
  },
};

/** One short turn of an agent aimock can't stand in for (Cursor: `real` in accepted.json), on its real provider and
 * pinned to a model its plan includes (accepted.json `model`): the reply comes back and the turn completes. The bot
 * replies with Codync's `send_message`, which Cursor asks about first, so that card is allowed, as a user would. Its
 * only scenario: no mocked one runs on a real agent (selection.mjs). */
const realTurn = {
  name: "real-turn",
  real: true,
  agents: ["cursor"],
  async run(t) {
    const { models = [] } = await t.api("agentModels", { backend: t.backend });
    if (!models.some((m) => m.id === t.model)) throw new Error(`the pinned model ${t.model} is not among ${models.map((m) => m.id).join(", ")}: pin another its plan includes in accepted.json`);
    const bot = await t.bot();
    await t.api("updateBot", { id: bot.id, model: t.model });
    // Only its reply: a real model picks its own calls, beside the account's key. The wait's failure names any other card.
    const allowing = t.answerCards(bot.id, "allow_once", (tool) => tool?.server === "chat" && tool.name === "send_message");
    return trustedReply(t, bot.id).finally(() => allowing.stop());
  },
};

/** The answer of the bot `botId` to one short message, its new folder trusted on the way. Cursor refuses that folder
 * until it is trusted: the turn ends at its card, which holds the message, and Trust sends it again on Cursor started
 * with `--trust` (docs/features/folder-trust.md). The model list ran in Codync's own probe folder, which needs no card. */
async function trustedReply(t, botId) {
  const first = await t.send(botId, "Reply with exactly the word: ok").done;
  const card = (await t.history(botId)).find((e) => e.data?.connectionRequest?.kind === "folderTrust" && e.data.connectionRequest.status === "pending");
  if (!card) return completedReply(first, await t.history(botId));
  await t.api("answerFolderTrust", { entryId: card.id, trust: true });
  let reply;
  const replied = async () => {
    const after = (await t.history(botId)).filter((e) => e.seq > card.seq);
    const failure = after.find((e) => e.kind === "notice" && e.data.style === "error");
    if (failure) throw new Error(`the trusted turn failed: ${failure.data.text}`);
    reply = after.findLast((e) => e.kind === "agent" && e.data.final)?.data.text;
    return reply !== undefined && (await t.state(botId))?.status === "idle";
  };
  // What the bot is at says why no reply came: "needsYou, Needs approval: Send message" (CI run 51176914941).
  await t.until(replied, "the reply after Trust", 1000, 180).catch(async (error) => {
    const bot = await t.state(botId);
    throw new Error(`${error.message} (the bot: ${bot?.status}, ${bot?.activity})`);
  });
  if (!/\bok\b/iu.test(reply)) throw new Error(`the reply wasn't ok: ${JSON.stringify(reply)}`);
  return `${t.model} answered ${JSON.stringify(reply)} after Trust`;
}

/** The reply of `answer`, a turn that had to complete with ok. */
function completedReply(answer, entries) {
  completed(answer, entries);
  if (!/\bok\b/iu.test(answer.reply ?? "")) throw new Error(`the reply wasn't ok: ${JSON.stringify(answer.reply)}`);
  return `answered ${JSON.stringify(answer.reply)} without a trust card`;
}

// In this order: `resume` restarts the host, and after `limit` the agent rests. Each scenario's mark comes from its
// name; `latency` sets how the scripted model streams its answer (`SLOW`: slowly). One a line: changes that each add
// one merge.
export const SCENARIOS = [
  // Stop checks the whole mock for silence. A previous bot can still be writing memory after compaction.
  goal,
  workflow,
  turn,
  call,
  deny,
  stopTool,
  stopAsking,
  stopThinking,
  stopSubagent,
  stopWaiting,
  stopStream,
  stopEarly,
  stopHook,
  stopQueued,
  mcp,
  mcpApproval,
  askBot,
  handOver,
  instructions,
  scriptApproval,
  testHost,
  plan,
  warmPatch,
  rebase,
  model,
  providers,
  providerAuth,
  providerLimit,
  projectProvider,
  mode,
  modeSwitch,
  thinkingModes,
  toolsMissing,
  npmBuild,
  question,
  openingMode,
  compaction,
  compactCommand,
  summaryPrompt,
  background,
  ownTurn,
  compactBeside,
  peer,
  commands,
  citations,
  skill,
  project,
  cacheTime,
  usage,
  resume,
  midResponse,
  limit,
  limitFallback,
  realTurn,
].map((scenario) => ({ ...scenario, mark: markOf(scenario.name), latency: scenario.latency ?? {} }));
