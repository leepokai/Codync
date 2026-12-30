import { execFileSync, spawn } from 'node:child_process'
import { closeSync, mkdirSync, mkdtempSync, openSync, readFileSync, rmSync } from 'node:fs'
import { createServer } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { hostBinary } from './sandbox.ts'

/** Marks a host's store as a cloud computer's (`remote::managed::set_managed`), or as one of the user's own again. */
export function markCloud(db: DatabaseSync, cloud: boolean) {
  if (cloud) db.prepare("INSERT INTO kv (k, v) VALUES ('cloud_managed', '1') ON CONFLICT (k) DO UPDATE SET v = '1'").run()
  else db.prepare("DELETE FROM kv WHERE k = 'cloud_managed'").run()
}

const freePort = () => new Promise<number>((resolve, reject) => {
  const server = createServer().once('error', reject)
  server.listen(0, '127.0.0.1', () => {
    const { port } = server.address() as { port: number }
    server.close(() => resolve(port))
  })
})

/** Another computer for the sandbox's to be in a network with: a second host of the same build, on data of its own
 * that goes with it, as host/tests start theirs (`serve_on`), with the cloud off unless `env` says which it uses. Not on
 * Windows, like `hostBinary`. */
export async function secondHost(env: Record<string, string> = { CODYNC_CLOUD: 'off' }) {
  const home = mkdtempSync(join(tmpdir(), 'codync-e2e-host-'))
  const shared = join(home, 'shared')
  mkdirSync(shared)
  const port = await freePort()
  const start = () => {
    const log = openSync(join(home, 'host.log'), 'a')
    const child = spawn(hostBinary(), ['serve', '--bind', '127.0.0.1', '--port', String(port)], {
      env: {
        ...process.env, CODYNC_HOME: home, CODYNC_AGENT_CHECKS: 'off', CODYNC_VAULT: 'folder',
        CODYNC_AGENT_SHIMS: 'off', CODYNC_NET_PROBE: `127.0.0.1:${port}`, ...env,
      },
      stdio: ['ignore', log, log],
    })
    closeSync(log)
    return child
  }
  let child = start()
  const quit = async () => {
    if (child.exitCode !== null) return
    const gone = new Promise((resolve) => child.once('exit', resolve))
    child.kill()
    await gone
  }
  const token = () => readFileSync(join(home, 'token'), 'utf8').trim()
  const call = async <T = Record<string, unknown>>(method: string, body: object = {}): Promise<T> => {
    const res = await fetch(`http://127.0.0.1:${port}/api/${method}`, {
      method: 'POST', headers: { Authorization: `Bearer ${token()}`, 'Content-Type': 'application/json' }, body: JSON.stringify(body),
    })
    if (!res.ok) throw new Error(`${method}: ${res.status} ${await res.text()}`)
    return await res.json() as T
  }
  return {
    home, shared, port, call,
    answers: () => call('hello').then(() => true, () => false),
    store: <T>(run: (db: DatabaseSync) => T): T => {
      const db = new DatabaseSync(join(home, 'codync.db'), { timeout: 10_000 })
      try {
        return run(db)
      } finally {
        db.close()
      }
    },
    /** `codync-host <args>` against it, with no terminal: what it printed and how it ended. */
    cli: (...args: string[]) => {
      try {
        return { ok: true, out: execFileSync(hostBinary(), [...args, '--port', String(port)], { env: { ...process.env, CODYNC_HOME: home }, encoding: 'utf8', stdio: 'pipe' }) }
      } catch (error) {
        const { stdout, stderr } = error as { stdout?: string; stderr?: string }
        return { ok: false, out: `${stdout}${stderr}` }
      }
    },
    /** Turned off, its data kept, until `restart`. */
    quit,
    restart: () => { child = start() },
    stop: async () => {
      await quit()
      rmSync(home, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 })
    },
  }
}
