import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { basename, delimiter, join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { json, text } from 'node:stream/consumers'
import { test } from 'node:test'
import { until } from '../../../tools/until.mjs'

const repository = join(import.meta.dirname, '../../..')
const TOKEN = 'stand-in-token'
const skip = process.platform === 'win32' && 'the programs a sandbox starts are stand-in scripts here'

/** The part of a host that pausing a routine touches, as the real one has it: bots, their routines and the event stream
 *  on loopback, and its store. `make` adds a bot with one routine, which is the *Check in* when it's the first lead's;
 *  `stopped` lists the tasks it was asked to stop; `busy` leaves that many health checks unanswered. */
function standInHost() {
  const [bots, routines, stopped] = [[], [], []]
  let unanswered = 0
  let checkIn = null
  const unsaved = new Map()
  const streams = new Set()
  const line = (event) => `data: ${JSON.stringify(event)}\n\n`
  const send = (event) => streams.forEach((stream) => stream.write(line(event)))
  const told = (bot) => ({ type: 'bot', bot: { work: [], ...bot } })
  /** The real host saves a bot's routine right after it tells of the bot, so whoever asks at once finds none yet. */
  const save = (botId) => {
    if (!unsaved.has(botId)) return
    const routine = unsaved.get(botId)
    unsaved.delete(botId)
    routines.push(routine)
    send({ type: 'entry', entry: { botId, kind: 'notice', data: { routineId: routine.id } } })
  }
  const methods = {
    routines({ botId }) {
      setImmediate(save, botId)
      return { routines: routines.filter((routine) => routine.botId === botId) }
    },
    setRoutineEnabled({ botId, id, enabled }) {
      return { routine: Object.assign(routines.find((routine) => routine.botId === botId && routine.id === id), { enabled }) }
    },
    stopWork({ taskId }) {
      stopped.push(taskId)
      return {}
    },
  }
  const server = createServer(async (request, response) => {
    const { pathname } = new URL(request.url, 'http://host')
    if (pathname === '/health') return unanswered > 0 ? unanswered-- : response.end('{}')
    if (request.headers.authorization !== `Bearer ${TOKEN}`) return response.writeHead(401).end('invalid token')
    if (pathname === '/events') {
      response.write([{ type: 'hello' }, ...bots.map(told)].map(line).join(''))
      return streams.add(response.on('close', () => streams.delete(response)))
    }
    try {
      response.end(JSON.stringify(methods[basename(pathname)](await json(request))))
    } catch (error) {
      response.writeHead(400).end(error.message)
    }
  })
  return {
    methods,
    stopped,
    busy: (checks) => { unanswered = checks },
    /** Listens on `port`, 0 for a free one; resolves to it. */
    listen: (port) => once(server.listen(port, '127.0.0.1'), 'listening').then(() => server.address().port),
    close() {
      server.close()
      server.closeAllConnections()
    },
    make(bot, routine) {
      bots.push(bot)
      if (bot.lead) checkIn ??= routine.id
      unsaved.set(bot.id, Object.assign(routine, { botId: bot.id }))
      send(told(bot))
    },
    /** Its store in the folder `data`, as it is when a host starts on it. */
    store(data) {
      for (const { id } of bots) save(id)
      const db = new DatabaseSync(join(data, 'codync.db'))
      db.exec('CREATE TABLE IF NOT EXISTS kv(k TEXT PRIMARY KEY, v TEXT NOT NULL)')
      const keep = db.prepare('INSERT OR REPLACE INTO kv VALUES (?, ?)')
      keep.run('routines.v1', JSON.stringify({ routines }))
      if (checkIn) keep.run('lead.checkIn', checkIn)
      db.close()
    },
  }
}

/** A linked worktree with this checkout's `npm run dev`, a home folder, and stand-ins for the programs a sandbox starts:
 *  a run writes nothing in this checkout, downloads no Electron and asks no real simulator or emulator. */
function worktree(t) {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), 'codync-dev-test-')))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  const [root, home, bin] = ['pause', 'home', 'bin'].map((name) => join(dir, name))
  for (const folder of ['tools', 'apps/desktop/tools', 'apps/desktop/src/shared', 'apps/shared/Config']) {
    const from = join(repository, folder)
    cpSync(from, join(root, folder), { recursive: true, filter: (path) => path === from || /\.(mjs|ts|plist)$/.test(path) })
  }
  mkdirSync(join(root, 'apps/desktop/resources'))
  mkdirSync(join(root, 'apps/desktop/node_modules/electron'), { recursive: true })
  writeFileSync(join(root, 'apps/desktop/node_modules/electron/path.txt'), 'electron')
  writeFileSync(join(root, '.git'), 'gitdir: nowhere\n')
  mkdirSync(bin)
  const program = (name, script) => writeFileSync(join(bin, name), `#!/bin/sh\n${script}\n`, { mode: 0o755 })
  program('codync-host', 'exec sleep 600')
  program('electron-vite', ': > "$HOME/app-started"; exec sleep 600')
  program('xcrun', 'exit 1')
  program('adb', 'exit 1')
  return { root, home, bin, data: join(home, '.codync-dev-pause') }
}

const soon = (what, check) => until(check, { timeout: 20_000, every: 20, what })

/** Runs the worktree's `npm run dev` script, with `host` answering on its host's port, until it has started the app. */
async function startSandbox(t, { root, home, bin, data }, host) {
  const port = await host.listen(0)
  host.close()
  mkdirSync(data, { recursive: true })
  host.store(data)
  writeFileSync(join(data, 'token'), TOKEN)
  writeFileSync(join(data, 'sandbox.json'), JSON.stringify({ worktree: root, port }))
  rmSync(join(home, 'app-started'), { force: true })
  const { ANDROID_HOME: _home, ANDROID_SDK_ROOT: _sdk, ...env } = process.env
  const child = spawn(process.execPath, ['--experimental-strip-types', '--no-warnings', join(root, 'apps/desktop/tools/dev.mjs')], {
    env: { ...env, HOME: home, PATH: `${bin}${delimiter}${env.PATH}`, CODYNC_HOST_BIN: join(bin, 'codync-host'), CODYNC_CLERK_SECRET_KEY: '' },
    stdio: ['ignore', 'pipe', 'pipe'],
  })
  const output = Promise.all([text(child.stdout), text(child.stderr)]).then((parts) => parts.join(''))
  const exited = once(child, 'exit')
  const stop = async () => {
    child.kill()
    host.close()
    await exited
  }
  t.after(stop)
  const reaches = (what, check) => Promise.race([
    soon(what, check),
    exited.then(async ([code]) => { throw new Error(`the sandbox ended (${code}) before ${what}: ${await output}`) }),
  ])
  // It wants its port free until it has started its host, whose process it writes down.
  await reaches('its host started', () => readFileSync(join(data, 'sandbox.json'), 'utf8').includes('hostPid'))
  await host.listen(port)
  await reaches('its app started', () => existsSync(join(home, 'app-started')))
  return { child, output, stop }
}

test("every start of a sandbox pauses the lead bot's own Check in, not another bot's", { skip }, async (t) => {
  const [checkout, host] = [worktree(t), standInHost()]
  const first = await startSandbox(t, checkout, host)
  // The host makes the lead some time after it starts, and a spec's bot may have a routine of the same name.
  const other = { id: 'other', name: 'Check in', enabled: true }
  const checkIn = { id: 'check-in', name: 'Check in', enabled: true }
  host.make({ id: 'tester', lead: false }, other)
  host.make({ id: 'lead', lead: true }, checkIn)
  await soon("the lead bot's Check in being paused", () => !checkIn.enabled)
  await first.stop()

  checkIn.enabled = true
  await startSandbox(t, checkout, host)
  await soon("the lead bot's Check in being paused again", () => !checkIn.enabled)
  assert.equal(other.enabled, true, "another bot's routine of the same name stays on")
})

test('a Check in that came due while the sandbox was off is stopped, and no other work of the lead', { skip }, async (t) => {
  const host = standInHost()
  const source = { kind: 'routine', id: 'check-in' }
  const ending = { id: 'ending-run', status: 'working', source }
  const work = [ending, { id: 'missed-run', status: 'working', source }, { id: 'earlier-run', status: 'done', source }, { id: 'own-task', status: 'working' }]
  const { stopWork } = host.methods
  // A run that ends by itself just before it is stopped: the real host refuses it too.
  host.methods.stopWork = ({ taskId }) => {
    if (taskId !== ending.id) return stopWork({ taskId })
    ending.status = 'done'
    throw new Error('that work has already ended')
  }
  host.make({ id: 'lead', lead: true, work }, { id: 'check-in', name: 'Check in', enabled: true })
  const { child } = await startSandbox(t, worktree(t), host)
  await soon('the missed run being stopped', () => host.stopped.length)
  assert.deepEqual(host.stopped, ['missed-run'])
  assert.equal(child.exitCode, null, 'the sandbox goes on')
})

test('the Check in goes by the id its host keeps, not by its name or by which bot leads now', { skip }, async (t) => {
  const host = standInHost()
  const work = (id) => [{ id: `${id}-run`, status: 'working', source: { kind: 'routine', id } }]
  const checkIn = { id: 'check-in', name: 'Morning look', enabled: true }
  const own = { id: 'own', name: 'Check in', enabled: true }
  const first = { id: 'first', lead: true, work: work('check-in') }
  host.make(first, checkIn)
  // The user made another bot the lead: the Check in, renamed since, stays with the first one.
  first.lead = false
  host.make({ id: 'lead', lead: true, work: work('own') }, own)
  await startSandbox(t, worktree(t), host)
  await soon('a run being stopped', () => host.stopped.length)
  assert.deepEqual({ checkIn: checkIn.enabled, own: own.enabled, stopped: host.stopped }, { checkIn: false, own: true, stopped: ['check-in-run'] })
})

test("a sandbox that can't pause Check in stops and says so, on a busy host too", { skip }, async (t) => {
  const host = standInHost()
  const { child, output } = await startSandbox(t, worktree(t), host)
  delete host.methods.setRoutineEnabled
  host.busy(2)
  host.make({ id: 'lead', lead: true }, { id: 'check-in', name: 'Check in', enabled: true })
  await soon('the sandbox stopping', () => child.exitCode !== null)
  assert.equal(child.exitCode, 1)
  assert.match(await output, /Couldn't pause the lead bot's Check in/)
})

test('a sandbox whose host is stopped from outside ends without a failure', { skip }, async (t) => {
  const [checkout, host] = [worktree(t), standInHost()]
  const { child, output } = await startSandbox(t, checkout, host)
  // As `tools/stop-port.mjs --sandbox` does at the end of a task, here while the lead is yet to be made.
  process.kill(JSON.parse(readFileSync(join(checkout.data, 'sandbox.json'), 'utf8')).hostPid)
  host.close()
  await soon('the sandbox ending', () => child.exitCode !== null)
  assert.equal(child.exitCode, 0)
  assert.doesNotMatch(await output, /Couldn't pause/)
})
