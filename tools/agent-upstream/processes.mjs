// The processes a check leaves behind: the host's tree once it's stopped, and daemons an agent detached on purpose.

import { execFile } from "node:child_process";
import { promisify } from "node:util";

const run = promisify(execFile);
// sleep-ok: the poll interval of `stopHost`, which ends when nothing is left or at its deadline.
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
// `ps` prints whole command lines (and, for `stopDaemons`, environments): far past execFile's 1 MiB default on a busy computer.
const PS = { maxBuffer: 64 * 1024 * 1024 };
// Daemons an agent detaches on purpose and shares with its other clients, listed on its docs/upstream-agents page:
// they may outlive the host (stopDaemons ends them after the check). Hermes's gateway, the supervisor each
// Hermes process keeps for exactly its own life (a leaked Hermes process is reported by itself), omp's per-user
// daemon (it exits by itself once no omp process uses it; an MCP server or other unit under it is still reported),
// and Cline's hub, which every Cline client runs its sessions in.
const DETACHED = /\bgateway run\b.*--idle-exit|hermes_cli\/process_supervisor\.sh \d+$|\bomp __omp_worker_daemon$| --cline-hub-daemon\b/u;

/** Ends what an agent detached on purpose to outlive the host (Hermes's gateway), found by the check's own HOME. */
export async function stopDaemons(home) {
  // The Windows job runs Claude Code alone, which detaches none.
  if (process.platform === "win32") return;
  const { stdout } = await run("ps", ["axeww", "-o", "pid=,command="], PS);
  for (const line of stdout.split("\n").filter((l) => l.includes(` HOME=${home} `))) {
    try {
      process.kill(Number(line.trim().split(/\s+/u)[0]), "SIGKILL");
    } catch (error) {
      // Ended by itself between ps and kill.
      if (error.code !== "ESRCH") throw error;
    }
  }
}

/** Stops the host and returns its descendants still running 10 s after it exited, if any (it returns as soon as none is). */
export async function stopHost(host) {
  const tree = descendants(await processTable(), host.pid);
  host.kill("SIGTERM");
  await new Promise((resolve) => (host.exitCode === null ? host.once("exit", resolve) : resolve()));
  let left = [];
  // sleep-ok: the poll interval of a loop that ends when nothing is left or after 10 s.
  for (const end = Date.now() + 10_000; Date.now() < end; await sleep(500)) {
    // Compared by command line too, so a pid reused since reads as gone.
    const alive = new Map((await processTable()).map((p) => [p.pid, p.command]));
    left = tree.filter((p) => alive.get(p.pid) === p.command && !DETACHED.test(p.command));
    if (!left.length) break;
  }
  return left.map((p) => `${p.pid} ${p.command.slice(0, 200)}`).join("; ");
}

/** Every process running, with its pid, parent pid and command line. */
export async function processTable() {
  if (process.platform === "win32") return windowsTable();
  const { stdout } = await run("ps", ["-eo", "pid=,ppid=,command="], PS);
  return stdout.split("\n").filter(Boolean).map((line) => {
    const [pid, ppid, ...command] = line.trim().split(/\s+/u);
    return { pid: Number(pid), ppid: Number(ppid), command: command.join(" ") };
  });
}

async function windowsTable() {
  const script = "Get-CimInstance Win32_Process | Select-Object ProcessId,ParentProcessId,CommandLine,@{n='Started';e={$_.CreationDate.Ticks}} | ConvertTo-Json -Compress";
  const { stdout } = await run("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", script], PS);
  return JSON.parse(stdout).map((p) => ({ pid: p.ProcessId, ppid: p.ParentProcessId, command: p.CommandLine ?? "", started: p.Started ?? 0 }));
}

/**
 * Every process under `root` in `table`. Windows keeps a dead parent's pid on its children and gives the pid out again,
 * so there (`started`) a process older than its parent isn't its child: the table could otherwise go round in circles.
 */
export function descendants(table, root) {
  const found = new Set();
  const under = (parent) => {
    for (const p of table) {
      if (p.ppid !== parent.pid || p.pid === root || found.has(p) || p.started < parent.started) continue;
      found.add(p);
      under(p);
    }
  };
  under(table.find((p) => p.pid === root) ?? { pid: root });
  return [...found];
}
