// The scripted model every adapter talks to. Whatever wire the agent speaks (Anthropic Messages, OpenAI Responses,
// Chat Completions, Gemini), aimock hands it the request in one shape: the turn's user message, the tools offered and
// the tool results so far. A scenario's prompt starts with its mark (`CODYNC-<NAME>`); the model answers by that mark,
// "ok" to anything without one (titles, summaries).

// The shell tool's name in each agent's tool list (Claude Code's Bash, Codex's exec_command, Hermes's terminal,
// Grok's run_terminal_command, Antigravity's run_command, ...).
const SHELL = /^(bash|shell|shell_command|exec_command|run_shell_command|run_terminal_cmd|run_terminal_command|terminal|execute|exec|run_command)$/i;

/** The mark of the scenario `name`, which its messages start with. */
export const markOf = (name) => `CODYNC-${name.toUpperCase()}`;

export const textOf = (content) => (typeof content === "string" ? content : (content ?? []).map((part) => part.text ?? "").join(""));

/** The scenario mark of `request`'s turn, its user message and what came after it, or null for a request of no scenario. */
export function turnOf(request) {
  const last = request.messages.findLastIndex((m) => m.role === "user");
  const prompt = textOf(request.messages[last]?.content);
  // The last mark: a reopened session's first message may quote earlier ones before it.
  const mark = [...prompt.matchAll(/CODYNC-[A-Z0-9-]+/gu)].at(-1)?.[0] ?? null;
  return { mark, prompt, after: request.messages.slice(last + 1) };
}

/** The result of the turn's tool call, once it is back. */
export function toolResult(after) {
  // Antigravity sends its tool results in a "model" turn, which aimock reads as an empty assistant message.
  return after.find((m) => m.role === "tool") ?? after.find((m, i) => i > 0 && after[i - 1].tool_calls && m.role === "assistant" && !m.tool_calls && !m.content);
}

/** A call of the agent's shell tool running `command`, or a reply saying there is none. */
export function shellCall(request, command, extra = {}) {
  const tool = (request.tools ?? []).find((t) => SHELL.test(t.function.name));
  if (!tool) return { content: `no shell tool among ${(request.tools ?? []).map((t) => t.function.name).join(", ")}` };
  return call(tool, { ...shellArguments(tool.function.parameters, request, command), ...extra });
}

/** A call of the first offered tool whose name matches `name`, with `args`, or a reply saying there is none. */
export function toolCall(request, name, args) {
  const tool = (request.tools ?? []).find((t) => name.test(t.function.name));
  if (!tool) return { content: `no ${name} tool among ${(request.tools ?? []).map((t) => t.function.name).join(", ")}` };
  const props = tool.function.parameters?.properties ?? {};
  if ("toolSummary" in props) args = { ...args, toolSummary: "Scenario tool call" };
  return call(tool, args);
}

const call = (tool, args) => ({ toolCalls: [{ name: tool.function.name, arguments: JSON.stringify(args), ...(tool.namespace ? { namespace: tool.namespace } : {}) }] });

/** The command in whatever argument the tool's schema names, asking to leave the sandbox where the tool can. */
function shellArguments(schema, request, command) {
  const props = schema?.properties ?? {};
  const key = ["command", "cmd", "commands", "CommandLine"].find((k) => k in props) ?? Object.keys(props)[0];
  const args = { [key]: props[key]?.type === "array" ? ["bash", "-lc", command] : command };
  if ("description" in props) args.description = "Run the scenario's command";
  // Codex and DeepSeek Harness run commands in a sandbox where writing asks nothing: leaving it (Codex's
  // require_escalated, DeepSeek Harness's widest sandbox, its enum's last value) is what asks the user.
  if ("sandbox_permissions" in props) {
    const levels = props.sandbox_permissions.enum ?? ["require_escalated"];
    Object.assign(args, { sandbox_permissions: levels.includes("require_escalated") ? "require_escalated" : levels.at(-1), justification: "Run the scenario's command" });
  }
  // Antigravity's run_command has its own metadata fields (older builds also require Cwd and toolAction; newer agy sets additionalProperties: false).
  if ("Cwd" in props) {
    const listed = textOf(request.messages.find((m) => m.role === "system")?.content).match(/Active Workspaces:\n((?:- .*\n)+)/u)?.[1] ?? "";
    const cwd = listed.split("\n").map((line) => line.slice(2)).find((dir) => dir && !dir.endsWith("/bot-memory"));
    args.Cwd = cwd;
  }
  if ("WaitMsBeforeAsync" in props) args.WaitMsBeforeAsync = 10000;
  if ("toolSummary" in props) args.toolSummary = "Scenario command";
  if ("toolAction" in props) args.toolAction = "Running the scenario";
  return args;
}
