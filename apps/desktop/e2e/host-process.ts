// What tells about a running host and its local cloud from outside, free of Playwright and of `__dirname`: a phone flow's
// setup script (apps/maestro/groups-across-setup.mjs) runs it in plain Node, as an ES module.
import { execFileSync } from 'node:child_process'
import { realpathSync } from 'node:fs'
import { join } from 'node:path'

/** The process listening on TCP `port`: `lsof`, or on Windows `netstat`'s owning PID column. */
export function listener(port: number) {
  if (process.platform !== 'win32') return Number(execFileSync('lsof', ['-t', '-sTCP:LISTEN', `-iTCP:${port}`], { encoding: 'utf8' }).trim())
  // "  TCP    0.0.0.0:19300    0.0.0.0:0    LISTENING    4242"
  const row = execFileSync('netstat', ['-ano', '-p', 'TCP'], { encoding: 'utf8' })
    .split(/\r?\n/)
    .map((line) => line.trim().split(/\s+/))
    .find((cols) => cols[3] === 'LISTENING' && cols[1]?.endsWith(`:${port}`))
  if (!row) throw new Error(`Nothing listens on port ${port}.`)
  return Number(row[4])
}

/** The binary the host on `port` runs from. Not on Windows. */
export function binaryOn(port: number) {
  const pid = listener(port)
  if (process.platform === 'linux') return realpathSync(`/proc/${pid}/exe`)
  return execFileSync('ps', ['-o', 'comm=', '-p', String(pid)], { encoding: 'utf8' }).trim()
}

/** Runs `sql` on the local cloud of the sandbox whose data is in `home`; `cloud` is the repository's folder of it. */
export function localD1(cloud: string, home: string, sql: string): unknown[] {
  const out = execFileSync('npx', ['wrangler', 'd1', 'execute', 'DB', '--local', '--env', 'local', '--persist-to', join(home, 'cloud/wrangler'), '--json', '--command', sql], { cwd: cloud, encoding: 'utf8' })
  return (JSON.parse(out.slice(out.indexOf('['))) as { results: unknown[] }[]).flatMap((r) => r.results)
}
