// Self-check for the host's process tree (processes.mjs): node tools/agent-upstream/processes-test.mjs
import assert from "node:assert/strict";
// As a namespace, so the Prove check, which runs this beside the code from before the fix, sees it fail and not break.
import * as processes from "./processes.mjs";

const pids = (table, root) => processes.descendants(table, root).map((p) => p.pid).sort((a, b) => a - b);

const unix = [{ pid: 1, ppid: 0 }, { pid: 10, ppid: 1 }, { pid: 11, ppid: 10 }, { pid: 12, ppid: 11 }, { pid: 20, ppid: 1 }];
assert.deepEqual(pids(unix, 10), [11, 12], "children and theirs, no one else's");

// 12 was given to a process started after 11, whose parent it once was.
const reused = [
  { pid: 10, ppid: 1, started: 5 },
  { pid: 12, ppid: 11, started: 9 },
  { pid: 11, ppid: 12, started: 7 },
  { pid: 13, ppid: 10, started: 6 },
  { pid: 14, ppid: 10, started: 2 },
];
assert.deepEqual(pids(reused, 10), [13], "a process older than its parent is no child of it");
assert.deepEqual(pids([{ pid: 0, ppid: 0, started: 0 }, { pid: 4, ppid: 0, started: 0 }], 0), [4], "a process that is its own parent ends the walk");
// The host's own parent ended, and its pid went to a process the host started.
assert.deepEqual(pids([{ pid: 9, ppid: 2, started: 3 }, { pid: 1, ppid: 9, started: 3 }, { pid: 2, ppid: 1, started: 3 }], 9), [1, 2], "a circle ends the walk");
console.log("processes: all checks passed");
