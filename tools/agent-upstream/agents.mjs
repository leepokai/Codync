// How each agent reaches the scripted model: the environment, and any config file, that point its provider at aimock
// on an API key inside the check's own home, and make its shell tool ask before it runs. Add an agent here together
// with its row in accepted.json and its install step in .github/workflows/agent-upstream.yml.

import { execFileSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, writeFileSync } from "node:fs";
import path from "node:path";
import { markOf } from "./model.mjs";

// What the Claude Code home holds for its scenarios: the file its UserPromptSubmit hook leaves once it ran on
// stop-hook's message. A skill of the user's, in Claude Code's home and Codex's, and the word its body holds.
export const CLAUDE_HOOK_RAN = "hook-ran";
export const SKILL = "codync-check";
export const SKILL_WORD = "codync-check-skill-body";

// The smallest MCP server: one tool, `demo_echo`, that answers with the text it got.
const ECHO_SERVER = `import { createInterface } from "node:readline";
const tools = [{ name: "demo_echo", description: "Echo text", inputSchema: { type: "object", properties: { text: { type: "string" } }, required: ["text"] } }];
for await (const line of createInterface({ input: process.stdin })) {
  const { id, method, params } = JSON.parse(line);
  if (id === undefined) continue;
  const result = method === "initialize" ? { protocolVersion: params.protocolVersion, capabilities: { tools: {} }, serverInfo: { name: "demo", version: "1" } }
    : method === "tools/list" ? { tools }
    : method === "tools/call" ? { content: [{ type: "text", text: "echoed " + params.arguments.text }] } : {};
  console.log(JSON.stringify({ jsonrpc: "2.0", id, result }));
}
`;

/** Environment that points `backend` at the mock on `url`, writing any config it needs under `home`; `env` is the
 * environment the agent starts in, for anything run here. */
export function pointAtMock(backend, { url, home, env }) {
  const setup = AGENTS[backend];
  if (!setup) throw new Error(`no aimock setup for ${backend} in agents.mjs`);
  return setup({ url, home, env });
}

// The CLI of an agent that runs either on it or on its registry build, and a version of it too old for its own ACP
// server, so the host runs the registry build instead (backends::antigravity).
const OLD_CLIS = { antigravity: { bin: "agy", version: "1.0.0" } };

/** `env` with `backend`'s CLI replaced by one too old to run, in `dir`: the registry build runs. Its PATH drops every
 * folder that holds the real one; the check's own HOME already hides `~/.local/bin`. */
export function withOldCli(backend, env, dir) {
  const old = OLD_CLIS[backend];
  if (!old) throw new Error(`${backend} has no CLI to replace in agents.mjs`);
  const stub = put(dir, old.bin, `#!/bin/sh\necho ${old.version}\n`);
  chmodSync(stub, 0o755);
  const kept = (env.PATH ?? "").split(path.delimiter).filter((folder) => folder && !existsSync(path.join(folder, old.bin)));
  return { ...env, PATH: [dir, ...kept].join(path.delimiter) };
}

/** `text` at `home`/`relative`, folders made. */
export function put(home, relative, text) {
  const file = path.join(home, relative);
  mkdirSync(path.dirname(file), { recursive: true });
  writeFileSync(file, text);
  return file;
}

/** The provider whose only model the mock refuses with a 401 (the provider-auth scenario), beside the one that answers.
 * Its key is written in the config, so it doesn't need the variable on its `env` list. */
export const LOCKED = { provider: "locked", model: "refused", env: ["UPSTREAM_CHECK_OTHER_KEY"] };
/** The provider whose only model the mock answers with a used-up quota (the provider-limit scenario). */
export const SPENT = { provider: "spent", model: "used-up" };
/** The providers whose key or address is in a variable that the agent isn't given (the provider-auth scenario). */
export const UNSET = [
  { provider: "keyless", model: "no-key", variable: "UPSTREAM_CHECK_KEY", options: { apiKey: "{env:UPSTREAM_CHECK_KEY}" } },
  { provider: "listed", model: "no-listed-key", variable: "UPSTREAM_CHECK_LISTED", env: ["UPSTREAM_CHECK_LISTED"], options: { apiKey: undefined } },
  { provider: "homeless", model: "no-address", variable: "UPSTREAM_CHECK_URL", options: { baseURL: "{env:UPSTREAM_CHECK_URL}" } },
];

/** OpenCode's providers, all on the mock at `url`: each has a key of its own, none OpenCode's own account. */
const providers = (url) => Object.fromEntries([{ provider: "aimock", model: "mock" }, LOCKED, SPENT, ...UNSET].map(({ provider: name, model, env, options }) => [name,
  { npm: "@ai-sdk/openai-compatible", name, env, options: { baseURL: `${url}/v1`, apiKey: name, ...options }, models: { [model]: { name: model, tool_call: true } } }]));

/** OpenCode's inline config on the mock at `url`. No OpenCode mode asks before a shell command by default: `bash` asks,
 * and what else `ask` names. `demo`: with an MCP server of the user's own, its script under that folder. */
export const openCodeConfig = (url, { ask = [], demo } = {}) => JSON.stringify({
  model: "aimock/mock",
  permission: Object.fromEntries(["bash", ...ask].map((action) => [action, "ask"])),
  provider: providers(url),
  ...(demo ? { mcp: { demo: { type: "local", command: [process.execPath, put(demo, "echo-server.mjs", ECHO_SERVER)] } } } : {}),
});

/** Copilot's command on Anthropic's wire to the mock at `url`, for a scenario of what it says only there. The others go
 * over OpenAI's (`AGENTS.copilot`): on a Claude model Copilot hides the MCP tools they call behind a search. */
export const copilotOnAnthropic = (url) =>
  `env COPILOT_PROVIDER_TYPE=anthropic COPILOT_PROVIDER_BASE_URL=${url} COPILOT_MODEL=claude-opus-5-5 copilot --acp --stdio`;

const AGENTS = {
  // Claude Code gives up on a failed request at once (the limit scenario's usage limit, not minutes of retries). A
  // UserPromptSubmit hook in its user settings holds the stop-hook scenario's message for 4 s, leaving a mark that it ran,
  // and a skill of the user's is one the commands scenario looks for.
  claude: ({ url, home }) => {
    const hook = put(home, ".claude/hold.sh", `#!/bin/sh\ngrep -q ${markOf("stop-hook")} && touch "${home.replaceAll("\\", "/")}/${CLAUDE_HOOK_RAN}" && sleep 4\nexit 0\n`); // sleep-ok: the hook is the product under test: it must hold the message 4 s for the stop to land inside it.
    put(home, `.claude/skills/${SKILL}/SKILL.md`, `---\nname: ${SKILL}\ndescription: The upstream check's own skill\n---\nSay ok.\n`);
    put(home, ".claude.json", JSON.stringify({ hasCompletedOnboarding: true, numStartups: 3, projects: {}, mcpServers: {} }));
    put(home, ".claude/settings.json", JSON.stringify({ hooks: { UserPromptSubmit: [{ hooks: [{ type: "command", command: `sh "${hook.replaceAll("\\", "/")}"` }] }] } }));
    return { ANTHROPIC_BASE_URL: url, ANTHROPIC_API_KEY: "aimock", CLAUDE_CODE_MAX_RETRIES: "0" };
  },

  // Codex signed in to ChatGPT ignores OPENAI_BASE_URL: a provider of its own, on an API key, points it at the mock.
  codex: ({ url, home }) => {
    put(home, `.agents/skills/${SKILL}/SKILL.md`, `---\nname: ${SKILL}\ndescription: The upstream check's own skill\n---\n${SKILL_WORD}: say ok.\n`);
    // An MCP server of the user's own whose tools Codex asks about itself, for the `mcp-approval` scenario.
    const echo = put(home, "echo-server.mjs", ECHO_SERVER);
    put(home, ".codex/config.toml", [
      'model = "gpt-5.1"', 'model_provider = "aimock"', 'preferred_auth_method = "apikey"', "",
      "[model_providers.aimock]", 'name = "aimock"', `base_url = "${url}/v1"`, 'env_key = "OPENAI_API_KEY"', 'wire_api = "responses"', "",
      // Codex offers request_user_input outside Plan mode only with this feature: the `question` scenario needs it.
      "[features]", "default_mode_request_user_input = true", "",
      "[mcp_servers.demo]", `command = ${JSON.stringify(process.execPath)}`, `args = [${JSON.stringify(echo)}]`, 'default_tools_approval_mode = "prompt"', "",
    ].join("\n"));
    return { CODEX_HOME: path.join(home, ".codex"), OPENAI_API_KEY: "aimock" };
  },

  // Copilot's BYOK provider: no GitHub login, and offline so it reaches nothing but the mock.
  copilot: ({ url }) => ({
    COPILOT_PROVIDER_BASE_URL: `${url}/v1`, COPILOT_PROVIDER_TYPE: "openai", COPILOT_PROVIDER_API_KEY: "aimock",
    COPILOT_MODEL: "gpt-4.1", COPILOT_OFFLINE: "true", COPILOT_AUTO_UPDATE: "false",
  }),

  // Pi reads its providers from ~/.pi/agent/models.json. Pi itself never asks before a command: a gate extension (pi's
  // own permission-gate example) asks through ctx.ui.confirm, which pi-acp turns into the ACP permission request.
  pi: ({ url, home }) => {
    put(home, ".pi/agent/extensions/gate.js", [
      "export default function (pi) {",
      '  pi.on("tool_call", async (event, ctx) => {',
      '    if (event.toolName !== "bash") return undefined;',
      '    const ok = await ctx.ui.confirm("Run this command?", event.input.command);',
      '    return ok ? undefined : { block: true, reason: "Blocked by user" };',
      "  });",
      "}",
      "",
    ].join("\n"));
    const provider = { baseUrl: `${url}/v1`, api: "openai-completions", apiKey: "aimock", models: [{ id: "mock" }] };
    put(home, ".pi/agent/models.json", JSON.stringify({ providers: { aimock: provider } }));
    put(home, ".pi/agent/settings.json", JSON.stringify({ defaultProvider: "aimock", defaultModel: "mock" }));
    return {};
  },

  // oh-my-pi reads the Anthropic key and base URL from the environment, like Claude Code.
  omp: ({ url }) => ({ ANTHROPIC_BASE_URL: url, ANTHROPIC_API_KEY: "aimock" }),

  // OpenCode on a provider of its own, with its free online models off so no other model is offered.
  opencode: ({ url }) => ({
    OPENCODE_CONFIG_CONTENT: openCodeConfig(url),
    OPENCODE_DISABLE_FREE_MODELS: "1",
    OPENCODE_DISABLE_AUTOUPDATE: "1",
  }),

  // Grok Build: a custom model on Chat Completions with its own key, made the default, and xAI's own endpoints moved
  // to the mock, so nothing reaches xAI without a login.
  grok: ({ url, home }) => {
    put(home, ".grok/config.toml", [
      "[cli]", "auto_update = false", "",
      "[models]", 'default = "aimock"', "",
      "[model.aimock]", 'model = "aimock"', 'name = "aimock"', `base_url = "${url}/v1"`, 'api_key = "aimock"', 'api_backend = "chat_completions"', "",
    ].join("\n"));
    return {
      XAI_API_KEY: "aimock", GROK_XAI_API_BASE_URL: `${url}/v1`, GROK_CLI_CHAT_PROXY_BASE_URL: `${url}/v1`,
      GROK_MODELS_BASE_URL: `${url}/v1`, GROK_TELEMETRY_ENABLED: "false",
    };
  },

  // DeepSeek Harness speaks Anthropic Messages to DEEPSEEK_BASE_URL (it appends /v1/messages); telemetry stays off.
  dsh: ({ url }) => ({ DEEPSEEK_BASE_URL: url, DEEPSEEK_API_KEY: "aimock", DSH_TELEMETRY_MODE: "DISABLED" }),

  // Hermes reads its provider from $HERMES_HOME/config.yaml: a custom OpenAI-compatible endpoint on an API key.
  hermes: ({ url, home, env: base }) => {
    // Hermes asks only before commands it deems dangerous: a pre_tool_call hook sends its terminal tool to the approval gate.
    const ask = put(home, ".hermes/ask.sh", `#!/bin/sh\necho '{"action": "approve", "message": "Run this command?"}'\n`);
    put(home, ".hermes/config.yaml", [
      "model:", "  provider: custom", "  default: gpt-4o", `  base_url: ${url}/v1`, "  api_key: aimock",
      "hooks:", "  pre_tool_call:", "    - matcher: terminal", `      command: sh ${ask}`, "hooks_auto_accept: true", "",
    ].join("\n"));
    const env = { HERMES_HOME: path.join(home, ".hermes") };
    // A new home builds its dependency environment on first launch, and a second hermes starting meanwhile (the host's
    // sign-in check beside the session) fails with "no dependency environment is committed": build it first.
    execFileSync("hermes", ["acp", "--check"], { env: { ...base, ...env }, stdio: "ignore", timeout: 600_000 });
    return env;
  },

  // Antigravity's ACP server takes its auth method from settings.json under the Gemini home, and its Gemini client
  // (google-genai) the endpoint from GOOGLE_GEMINI_BASE_URL. `agy >= 1.5.25` needs `modelProvider: "gemini"` to use
  // that key and endpoint rather than signing in with Google.
  antigravity: ({ url, home }) => {
    put(home, ".gemini/antigravity-acp/settings.json", JSON.stringify({ auth: { type: "gemini-api-key" }, modelProvider: "gemini" }));
    // Gemini CLI is its fallback in `limit-fallback`: on the same key and mock, from the same folder.
    return AGENTS.gemini({ url, home });
  },

  // Gemini CLI on an API key (its settings' auth type), its Gemini client pointed at the mock. Folder trust off: Gemini
  // starts no stdio MCP server (Codync's tools) in a folder it doesn't trust, a row of docs/upstream-agents/gemini-cli.md.
  gemini: ({ url, home }) => {
    put(home, ".gemini/settings.json", JSON.stringify({ security: { auth: { selectedType: "gemini-api-key" }, folderTrust: { enabled: false } }, general: { disableAutoUpdate: true } }));
    return { GEMINI_API_KEY: "aimock", GOOGLE_GEMINI_BASE_URL: url };
  },

  // Qwen Code on its OpenAI-compatible auth type, with the endpoint, key and model from the environment.
  qwen: ({ url, home }) => {
    put(home, ".qwen/settings.json", JSON.stringify({ security: { auth: { selectedType: "openai" } }, model: { name: "mock" } }));
    return { OPENAI_BASE_URL: `${url}/v1`, OPENAI_API_KEY: "aimock", OPENAI_MODEL: "mock" };
  },

  // Kilo is an OpenCode fork: the same config, in its own variable.
  kilo: ({ url }) => ({
    KILO_CONFIG_CONTENT: JSON.stringify({
      model: "aimock/mock",
      permission: { bash: "ask" },
      provider: { aimock: { npm: "@ai-sdk/openai-compatible", name: "aimock", options: { baseURL: `${url}/v1`, apiKey: "aimock" }, models: { mock: { name: "mock", tool_call: true } } } },
    }),
    KILO_DISABLE_AUTOUPDATE: "1",
    KILO_DISABLE_MODELS_FETCH: "1",
  }),

  // Kimi Code takes a model of its own from the environment (its env-model config), here on the OpenAI wire.
  kimi: ({ url }) => ({
    KIMI_MODEL_NAME: "mock", KIMI_MODEL_API_KEY: "aimock", KIMI_MODEL_PROVIDER_TYPE: "openai", KIMI_MODEL_BASE_URL: `${url}/v1`,
    KIMI_CODE_NO_AUTO_UPDATE: "1",
  }),

  // Cline's OpenAI-compatible provider, saved by its own `cline auth` into the check's home. Its ACP server starts a
  // session only after a sign-in, or with CLINE_API_KEY set (on the provider CLINE_PROVIDER names).
  cline: ({ url, env }) => {
    execFileSync("cline", ["auth", "-p", "openai", "-k", "aimock", "-m", "mock", "-b", `${url}/v1`], { env, stdio: "ignore", timeout: 120_000 });
    return { CLINE_API_KEY: "aimock", CLINE_PROVIDER: "openai-compatible" };
  },

  // goose's OpenAI provider on the mock, the key from the environment rather than the keychain.
  goose: ({ url }) => ({
    GOOSE_PROVIDER: "openai", GOOSE_MODEL: "gpt-4o", OPENAI_HOST: url, OPENAI_API_KEY: "aimock", GOOSE_DISABLE_KEYRING: "1",
    GOOSE_MODE: "approve", GOOSE_TELEMETRY_ENABLED: "false",
  }),
};
