// The upstream check: each adapter in accepted.json whose ACP registry version moved (every one with --all) runs the
// scenarios (scenarios.mjs) through a real Codync host, with aimock standing in for the provider: no login, no tokens.
// The host downloads the registry's latest build itself, as every computer running Codync does within a day.
//
// Each agent gets a host of its own and each scenario a new bot in it; an agent passes when every scenario passes
// (or fails only where accepted.json lists it as known) and no agent process outlives the stopped host.
//
//   node check.mjs <codync-host binary> [--all] [--only <backend>] [--scenario <name>[,<name>...]]
//
// Exits 1 when an adapter fails; with GITHUB_STEP_SUMMARY set, writes a table of what ran.

import { LLMock } from "@copilotkit/aimock";
import { execFile, spawn } from "node:child_process";
import { appendFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { homedir } from "node:os";
import path from "node:path";
import { pointAtMock, withOldCli } from "./agents.mjs";
import { driver, sleep } from "./driver.mjs";
import { turnOf } from "./model.mjs";
import { stopDaemons, stopHost } from "./processes.mjs";
import { SCENARIOS } from "./scenarios.mjs";
import { checkSelection, restartBetween, scenariosOf } from "./selection.mjs";

const REGISTRY = "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";
// What a provider answers to a missing, expired or revoked API key.
const KEY_REFUSED = /api.?key|unauthori[sz]ed|unauthenticated|\b401\b|expired|invalid.{0,20}(key|token|credential)|not (logged|signed) in|authenticat/iu;

const [hostBin, ...flags] = process.argv.slice(2);
if (!hostBin) throw new Error("usage: node check.mjs <codync-host> [--all] [--only <backend>] [--scenario <name>[,<name>...]]");
const flag = (name) => (flags.includes(name) ? flags[flags.indexOf(name) + 1] : null);
const all = flags.includes("--all");
const only = flag("--only");
const picked = flag("--scenario")?.split(",");
const accepted = JSON.parse(readFileSync(new URL("accepted.json", import.meta.url), "utf8")).agents;
checkSelection(accepted, SCENARIOS, only, picked);
const registry = await (await fetch(REGISTRY, { signal: AbortSignal.timeout(30_000) })).json();
const latest = Object.fromEntries(registry.agents.map((agent) => [agent.id, agent.version]));

const rows = [];
const started = Date.now();
for (const [id, { backend, version = "-", mode, registry: listed = true, server, known = {}, real = false, model, key, renew }] of Object.entries(accepted)) {
  if (only && only !== backend) continue;
  // A real agent runs only when named: its job alone holds its key (agent-upstream.yml), never the mocked agents' job.
  if (real && !only) continue;
  // An agent outside the ACP registry runs on its installed CLI: no version to follow, so it runs every time.
  const now = listed ? latest[id] : "installed";
  if (!now) {
    rows.push({ id, scenario: "-", version, now: "missing", result: "failed", detail: "no longer in the ACP registry" });
    continue;
  }
  if (listed && !all && !only && now === version) {
    rows.push({ id, scenario: "-", version, now, result: "unchanged" });
    continue;
  }
  const scenarios = scenariosOf(SCENARIOS, backend, picked, real);
  if (!scenarios.length) {
    console.log(`${id}: none of ${picked.join(", ")} runs on ${backend}`);
    continue;
  }
  console.log(`${id} ${version} -> ${now}: ${scenarios.map((s) => s.name).join(", ")} on ${backend}`);
  const at = Date.now();
  const results = real && !process.env[key]
    ? [{ scenario: "key", result: "failed", detail: `no ${key} in the environment` }]
    : await runAgent(backend, mode, scenarios, server, real ? { model, key } : null);
  for (const result of results) {
    // A real agent's failure says how to renew its key: missing, or refused by its provider (expired or revoked).
    if (real && result.result === "failed" && (result.scenario === "key" || KEY_REFUSED.test(result.detail))) result.detail = `${renew}: ${result.detail}`;
    const { reason, match } = known[result.scenario] ?? {};
    // Known only as the failure it names: any other failure of that scenario still fails.
    if (reason && result.result === "failed" && new RegExp(match, "u").test(result.detail)) Object.assign(result, { result: "known", detail: `${reason} (${result.detail})` });
    else if (reason && result.result === "passed") Object.assign(result, { result: "fixed?", detail: `passes now, though accepted.json lists it as known (${reason}): drop that entry. ${result.detail}` });
    rows.push({ id, version, now, ...result });
  }
  console.log(`${id}: ${Math.round((Date.now() - at) / 1000)} s`);
}

const table = [
  "| Adapter | Scenario | Accepted | Registry | Result | Detail |",
  "| --- | --- | --- | --- | --- | --- |",
  ...rows.map((r) => `| ${r.id} | ${r.scenario} | ${r.version} | ${r.now} | ${r.result} | ${(r.detail ?? "").replace(/[|\n]/g, " ").slice(0, 1200)} |`),
].join("\n");
console.log(table);
console.log(`\n${Math.round((Date.now() - started) / 1000)} s in all`);
// The table cuts each detail short: a failure's whole message (with the host's log) follows it.
for (const r of rows.filter((row) => row.result === "failed")) console.log(`\n## ${r.id} failed\n${r.scenario}: ${r.detail}`);
if (process.env.GITHUB_STEP_SUMMARY) {
  // A new version is accepted only when every scenario on it passed (known failures aside).
  const passed = (id) => rows.filter((r) => r.id === id).every((r) => r.result !== "failed");
  const moved = [...new Set(rows.filter((r) => r.now !== r.version && r.now !== "installed" && r.result !== "unchanged").map((r) => r.id))]
    .filter(passed)
    .map((id) => `${id} to ${rows.find((r) => r.id === id).now}`);
  const accept = moved.length ? `\n\nPassed on a new version: raise ${moved.join(", ")} in tools/agent-upstream/accepted.json.` : "";
  appendFileSync(process.env.GITHUB_STEP_SUMMARY, `## Upstream agents\n\n${table}${accept}\n`);
}
// Out, even with a failed scenario's card answering or event reading still waiting on its stopped host.
process.exit(rows.some((r) => r.result === "failed") ? 1 : 0);

/** `scenarios` on new bots of `backend` in `mode`, in a host of its own with a home of its own: a row for each. `server`
 * (`cli`/`registry`): the one an agent with both must run on, a row of its own. `real` ({ model, key }): an agent on its
 * real provider, not the mock, on the API key in the env var `key` and pinned to `model`. */
async function runAgent(backend, mode, scenarios, server, real) {
  const asked = [];
  const mock = new LLMock({ port: 0, responsesTools: "extended" });
  // Each scenario answers its own mark; a request of none (titles, summaries) gets "ok".
  // Every request's mark, model, key and text as the agent sent it (aimock's shape leaves some out: Claude Code's list
  // of skills) first, in a predicate that never matches, for scenarios that check what reached the model.
  mock.on({ predicate: (request, sent) => void asked.push({ mark: turnOf(request).mark, model: request.model, authorization: sent?.headers.authorization, raw: sent?.raw ?? "" }) }, () => ({ content: "never" }));
  // The longest match: one scenario's mark may open another's (`mcp`, `mcp-approval`).
  const longest = scenarios.toSorted((a, b) => b.mark.length - a.mark.length);
  const of = (request) => {
    const { mark } = turnOf(request);
    return longest.find((s) => mark === s.mark || mark?.startsWith(`${s.mark}-`));
  };
  // Gemini ends a tool call with STOP: aimock's FUNCTION_CALL is no Gemini finish reason, and agy >= 1.5.28 discards
  // the response ("unspecified provider stop reason"). Antigravity is the one backend on the Gemini wire.
  const finished = (reply) => (backend === "antigravity" && reply?.toolCalls && !reply.finishReason ? { ...reply, finishReason: "stop" } : reply);
  for (const scenario of scenarios) {
    mock.on({ predicate: (request) => of(request) === scenario }, (request) => finished(scenario.model(request, turnOf(request))), scenario.latency);
  }
  mock.on({ predicate: (request) => turnOf(request).mark === "CODYNC-NEXT" }, () => ({ content: "next-ok" }));
  mock.on({ predicate: () => true }, () => ({ content: "ok" }));
  // Outside the temporary folders: the sandbox leaves those writable, so a plan thread whose home is there keeps the gate.
  const base = path.join(homedir(), ".cache", "codync-agent-upstream");
  mkdirSync(base, { recursive: true });
  const root = mkdtempSync(path.join(base, "cu-"));
  await mock.start();
  const [home, data] = ["h", "d"].map((dir) => path.join(root, dir));
  const port = String(19500 + Math.floor(Math.random() * 400));
  let host;
  let log = "";
  const results = [];
  const request = (url, init = {}) => {
    const token = readFileSync(path.join(data, "token"), "utf8").trim();
    return fetch(`http://127.0.0.1:${port}${url}`, { ...init, headers: { ...init.headers, authorization: `Bearer ${token}` } });
  };
  let env;
  const send = (args, done) => execFile(hostBin, ["send", "--port", port, ...args], { env }, (_, stdout) => done(stdout));
  const t = driver({ request, send, asked, backend, mode, home, data, url: mock.url, model: real?.model });
  // The host's output so far, for a scenario that reads what the host logged.
  t.log = () => log;
  const startHost = async (extra = {}) => {
    host = spawn(hostBin, ["serve", "--bind", "127.0.0.1", "--port", port], { env: { ...env, ...extra }, stdio: ["ignore", "pipe", "pipe"] });
    host.stdout.on("data", (d) => (log += d));
    host.stderr.on("data", (d) => (log += d));
    // The registry loads after the host starts: until then its agents aren't available.
    for (let i = 0; ; i++) {
      const hello = await t.api("hello").catch(() => null);
      if (hello?.backends?.find((b) => b.id === backend)?.available) return;
      if (i > 90) throw new Error(`${backend} never became available`);
      await sleep(2000); // sleep-ok: the poll interval of the loop that waits for the agent to be available, 90 tries at most.
    }
  };
  try {
    for (const dir of [home, data]) mkdirSync(dir, { recursive: true });
    // Agents start here as a user's do, so with the MCP servers of their own config too, which is the check's own.
    const own = { ...withoutLogins(process.env), HOME: home, USERPROFILE: home, CODYNC_HOME: data, CODYNC_CLOUD: "off", CODYNC_ANALYTICS_ENV: "dev", CODYNC_AGENT_SHIMS: "off", CODYNC_USER_MCP_SERVERS: "on" };
    const base = server === "registry" ? withOldCli(backend, own, path.join(root, "old-cli")) : own;
    env = real
      ? { ...base, [real.key]: process.env[real.key] }
      : { ...base, ...pointAtMock(backend, { url: mock.url, home, env: base }) };
    await startHost();
    // A real agent has no download to wait out (its CLI is installed) and every turn uses up its plan: its scenario is its one turn.
    if (!real) await t.installed();
    t.restartHost = async (extra) => {
      const leftover = await stopHost(host);
      if (leftover) throw new Error(`agent processes outlived the host's restart: ${leftover}`);
      await startHost(extra);
    };
    for (const [index, scenario] of scenarios.entries()) {
      if (index && restartBetween(backend, scenarios[index - 1].name, scenario.name)) {
        console.log("  restarting host between scenarios");
        await t.restartHost();
      }
      const at = Date.now();
      const logged = log.length;
      console.log(`  ${scenario.name}`);
      try {
        results.push({ scenario: scenario.name, result: "passed", detail: `${await scenario.run(t, scenario.mark)} (${Math.round((Date.now() - at) / 1000)} s)` });
      } catch (error) {
        results.push({ scenario: scenario.name, result: "failed", detail: `${error.message}\n${log.slice(Math.max(logged, log.length - 1500))}` });
      }
    }
    const leftover = await stopHost(host);
    if (leftover) results.push({ scenario: "processes", result: "failed", detail: `agent processes outlived the host: ${leftover}` });
    // Which server ran: the host downloads a registry build into its own data folder, and an installed CLI needs none.
    const builds = path.join(data, "agents");
    const downloaded = existsSync(builds) ? readdirSync(builds) : [];
    const ran = downloaded.length ? "registry" : "cli";
    const detail = ran === "registry" ? `the registry build (${downloaded.join(", ")})` : "the installed CLI";
    console.log(`  ran on ${detail}`);
    if (server) results.push({ scenario: "server", result: ran === server ? "passed" : "failed", detail: `ran on ${detail}` });
  } catch (error) {
    results.push({ scenario: "host", result: "failed", detail: `${error.message}\n${log.slice(-1500)}` });
  } finally {
    host?.kill("SIGTERM");
    await stopDaemons(home);
    await mock.stop();
    rmSync(root, { recursive: true, force: true, maxRetries: 5, retryDelay: 500 });
  }
  return results;
}

/** The environment without provider credentials, so an agent can reach only the mock (OpenCode alone takes up any
 * DEEPSEEK_API_KEY it finds), and without the login folders a bot's shell names (host/crates/agent/src/accounts/agents.rs),
 * so it keeps to the check's home. */
function withoutLogins(env) {
  const login = /(_API_KEY|_AUTH_TOKEN|^GH_TOKEN|^GITHUB_TOKEN|^CLAUDE_CONFIG_DIR|^GEMINI_HOME|^GEMINI_CLI_HOME|^PI_CODING_AGENT_DIR)$/u;
  return Object.fromEntries(Object.entries(env).filter(([key]) => !login.test(key)));
}
