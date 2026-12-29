// The scripted model every adapter talks to. Whatever wire the agent speaks (Anthropic Messages, OpenAI Responses,
// Chat Completions, Gemini), aimock hands it the request in one shape: the turn's user message, the tools offered and
// the tool results so far. A scenario's prompt starts with its mark (`CODYNC-<NAME>`); the model answers by that mark,
// "ok" to anything without one (titles, summaries).

// The shell tool's name in each agent's tool list (Claude Code's Bash, Codex's exec_command, Hermes's terminal,
// Grok's run_terminal_command, Antigravity's run_command, Cline's run_commands, ...).
const SHELL = /^(bash|shell|shell_command|exec_command|run_shell_command|run_terminal_cmd|run_terminal_command|terminal|execute|exec|run_command|run_commands)$/i;

/** The mark of the scenario `name`, which its messages start with. */
export const markOf = (name) => `CODYNC-${name.toUpperCase()}`;

export const textOf = (content) => (typeof content === "string" ? content : (content ?? []).map((part) => part.text ?? "").join(""));

/** The scenario mark of `request`'s turn, its user message and what came after it, or null for a request of no scenario. */
export function turnOf(request) {
  // The last user message with a mark: an agent may add its own reminders as user messages after it (Grok's subagents).
  const marked = request.messages.findLastIndex((m) => m.role === "user" && textOf(m.content).includes("CODYNC-"));
  const last = marked >= 0 ? marked : request.messages.findLastIndex((m) => m.role === "user");
  const prompt = textOf(request.messages[last]?.content);
  // OpenCode 2.7 also quotes the marked message in a concurrent, tool-free title request.
  // Let the mock's default reply handle it, even when it arrives after the real opening.
  if (!request.tools?.length && prompt.startsWith("Here is the first message of the conversation:\n\n<message>\n")
      && prompt.endsWith("\n</message>\n\nReply with only the title.")) {
    return { mark: null, prompt, after: [] };
  }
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
  return call(tool, { ...shellArguments(tool.function, request, command), ...extra });
}

/** A call of the first offered tool whose name matches `name`, with `args`, or a reply saying there is none. */
export function toolCall(request, name, args) {
  const tool = (request.tools ?? []).find((t) => name.test(t.function.name));
  if (!tool) return { content: `no ${name} tool among ${(request.tools ?? []).map((t) => t.function.name).join(", ")}` };
  return call(tool, { ...ownFields(tool.function.parameters), ...args });
}

/** A call of the agent's own tool that reads `file` (Claude Code's Read, OpenCode's read, Antigravity's read_file). */
export function readCall(request, file) {
  const name = /^(read|read_file|view_file)$/iu;
  const props = (request.tools ?? []).find((t) => name.test(t.function.name))?.function.parameters?.properties ?? {};
  const key = ["file_path", "filePath", "AbsolutePath", "Path"].find((k) => k in props) ?? "path";
  return toolCall(request, name, { [key]: file });
}

/** A call of the agent's own tool that writes `content` to a new file (Hermes's write_file, Antigravity's
 * write_to_file): what its schema requires besides those is filled in. */
export function writeCall(request, file, content) {
  const name = /^(write|write_file|write_to_file|create_file|text_editor)$/iu;
  const schema = (request.tools ?? []).find((t) => name.test(t.function.name))?.function.parameters ?? {};
  const props = schema.properties ?? {};
  // The Gemini wire writes a type in capitals.
  const typeOf = (k) => String(props[k]?.type).toLowerCase();
  // A field it was renamed to: any text field that reads like one.
  const key = (names, like) => names.find((k) => k in props) ?? Object.keys(props).find((k) => typeOf(k) === "string" && like.test(k)) ?? names.at(-1);
  const filled = { boolean: false, integer: 1, number: 1, array: [], object: {} };
  const rest = (schema.required ?? []).map((k) => [k, props[k]?.enum?.[0] ?? filled[typeOf(k)] ?? "Scenario file"]);
  return toolCall(request, name, {
    ...Object.fromEntries(rest),
    ...("Overwrite" in props ? { Overwrite: true } : {}),
    ...("command" in props ? { command: "write" } : {}),
    [key(["file_path", "filePath", "TargetFile", "absolute_path", "path"], /file|path/iu)]: file,
    [key(["CodeContent", "file_text", "contents", "content"], /content|code|text/iu)]: content,
  });
}

/** The fields an agent adds to every tool for itself, filled where its schema has them (`agy acp` requires
 * `toolSummary` on MCP tools too). */
function ownFields(schema) {
  const props = schema?.properties ?? {};
  return Object.fromEntries([["toolSummary", "Scenario call"], ["toolAction", "Running the scenario"]].filter(([key]) => key in props));
}

/** A call of MCP server `server`'s tool `tool` with `args`: by its own name where the agent lists it, else through the
 * agent's way to its MCP tools (Antigravity's `call_mcp_tool`, OpenCode's Code Mode `execute`, Hermes's `tool_call`, oh-my-pi's
 * `xd://` devices, `eval` session tools or `eval` namespaces). Grok's `use_tool` isn't followed yet. */
export function mcpCall(request, server, tool, args) {
  const direct = toolCall(request, new RegExp(`${tool}$`, "u"), args);
  if (direct.toolCalls) return direct;
  const tools = (request.tools ?? []).map((t) => t.function);
  // Antigravity lists them behind its own `call_mcp_tool`.
  if (tools.some((t) => t.name === "call_mcp_tool")) return toolCall(request, /^call_mcp_tool$/u, { ServerName: server, ToolName: tool, Arguments: args });
  const system = systemText(request);
  // OpenCode's Code Mode catalog lists each MCP server as a namespace line: `- memory (4 tools, none shown)` up to
  // 2.5, a bare `- memory` (or `- memory // what it is`) since 2.6.
  if (tools.some((t) => t.name === "execute") && system.includes("# Code Mode") && new RegExp(`^- ${server}(?: |$)`, "mu").test(system)) {
    return toolCall(request, /^execute$/u, { code: `return await tools.${server}.${tool}(${JSON.stringify(args)});` });
  }
  const hermes = tools.find((t) => t.name === "tool_search")?.description?.match(new RegExp(`mcp__\\w+?__${tool}`, "u"))?.[0];
  if (hermes && tools.some((t) => t.name === "tool_call")) return toolCall(request, /^tool_call$/u, { calls: [{ name: hermes, arguments: args }] });
  // Qwen Code's deferred tools: `tool_call` with one tool's name and arguments, once `tool_search` showed its schema.
  if (namedBridge(request)) return toolCall(request, /^tool_call$/u, { name: `mcp__${server}__${tool}`, arguments: args });
  const device = system.match(new RegExp(`xd://(mcp__\\w*${tool})`, "u"))?.[1];
  if (device && tools.some((t) => t.name === "write")) {
    return toolCall(request, /^write$/u, { i: `Calling ${tool}`, path: `xd://${device}`, content: JSON.stringify(args) });
  }
  // oh-my-pi 19 lists them in `eval`'s description as session tools a cell calls (`await tool.<name>(args)`).
  const session = tools.find((t) => t.name === "eval")?.description?.match(new RegExp(`Session tool names:.*?\\b(mcp__\\w*${tool})\\b`, "u"))?.[1];
  if (session) {
    return toolCall(request, /^eval$/u, { language: "js", title: `Calling ${tool}`, code: `return await tool.${session}(${JSON.stringify(args)});` });
  }
  // Since 19.8.2 a server with more than 12 tools is one of `eval`'s namespaces, its tools not listed by name:
  // `- \`chat\`: … → help://eval/chat`, called as `await chat.<name>(args)`.
  const evalDocs = tools.find((t) => t.name === "eval")?.description ?? "";
  if (new RegExp(`^- \`${server}\`.*help://eval/${server}$`, "mu").test(evalDocs)) {
    return toolCall(request, /^eval$/u, { language: "js", title: `Calling ${tool}`, code: `return await ${server}.${tool}(${JSON.stringify(args)});` });
  }
  return direct;
}

/** Whether `request` offers Qwen Code's bridge to deferred tools: `tool_search`, then `tool_call` by name (Hermes's
 * takes a list of `calls` instead). */
export function namedBridge(request) {
  const tools = (request.tools ?? []).map((t) => t.function);
  const bridge = tools.find((t) => t.name === "tool_call")?.parameters?.properties ?? {};
  return tools.some((t) => t.name === "tool_search") && "name" in bridge && "arguments" in bridge;
}

const systemText = (request) => request.messages.filter((m) => m.role === "system").map((m) => textOf(m.content)).join("\n");

const call = (tool, args) => ({ toolCalls: [{ name: tool.function.name, arguments: JSON.stringify(args), ...(tool.namespace ? { namespace: tool.namespace } : {}) }] });

/** The command in whatever argument the tool's schema names, asking to leave the sandbox where the tool can. */
function shellArguments({ name, parameters: schema }, request, command) {
  const props = schema?.properties ?? {};
  const key = ["command", "cmd", "commands", "CommandLine"].find((k) => k in props) ?? Object.keys(props)[0];
  // An array is one command line (Codex), except a list of commands (Cline's run_commands).
  const array = name === "run_commands" ? [command] : ["bash", "-lc", command];
  const args = { ...ownFields(schema), [key]: props[key]?.type === "array" ? array : command };
  if ("description" in props) args.description = "Run the scenario's command";
  // Codex and DeepSeek Harness run commands in a sandbox where writing asks nothing: leaving it (Codex's
  // require_escalated, DeepSeek Harness's widest sandbox, its enum's last value) is what asks the user.
  if ("sandbox_permissions" in props) {
    const levels = props.sandbox_permissions.enum ?? ["require_escalated"];
    Object.assign(args, { sandbox_permissions: levels.includes("require_escalated") ? "require_escalated" : levels.at(-1), justification: "Run the scenario's command" });
  }
  // Antigravity's run_command also wants its working folder (newer agy sets additionalProperties: false).
  if ("Cwd" in props) {
    const listed = systemText(request).match(/Active Workspaces:\n((?:- .*\n)+)/u)?.[1] ?? "";
    const cwd = listed.split("\n").map((line) => line.slice(2)).find((dir) => dir && !dir.endsWith("/bot-memory"));
    args.Cwd = cwd;
  }
  if ("WaitMsBeforeAsync" in props) args.WaitMsBeforeAsync = 10000;
  return args;
}
