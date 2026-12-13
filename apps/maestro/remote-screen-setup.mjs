// The computer's side of `remote-screen.yaml`: turns Remote screen on (a host with no graphical session, such as CI's,
// starts with it off) and connects the stand-in screen helper (apps/desktop/e2e/screen-helper-stand-in.mjs: ffmpeg on
// PATH, apps/desktop's packages installed) to the sandbox's screen.sock. tools/maestro-run.mjs starts it before the
// flow and stops it after; SIGTERM disconnects the stand-in and puts Remote screen back as it was.
//   node apps/maestro/remote-screen-setup.mjs <sandbox port> "$(cat ~/.codync-dev-<sandbox name>/token)" ~/.codync-dev-<sandbox name>
import { spawn } from 'node:child_process'
import { join, resolve } from 'node:path'
import { createInterface } from 'node:readline'

const [port, token, home] = process.argv.slice(2)
if (!home) throw new Error('usage: remote-screen-setup.mjs <sandbox port> <token> <sandbox data folder>')
const api = async (method, body = {}) => {
  const res = await fetch(`http://127.0.0.1:${port}/api/${method}`, {
    method: 'POST',
    headers: { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (!res.ok) throw new Error(`${method}: ${res.status} ${await res.text()}`)
  return res.json()
}

const { screen } = await api('hello')
await api('setScreenEnabled', { enabled: true })
const standIn = spawn(process.execPath, [resolve(import.meta.dirname, '../desktop/e2e/screen-helper-stand-in.mjs'), join(home, 'screen.sock')],
  { stdio: ['ignore', 'pipe', 'inherit'] })
const ended = (code) => {
  console.error(`the stand-in screen helper ended (${code})`)
  process.exit(1)
}
// The stand-in ending on our own SIGTERM is no failure, and must not exit before Remote screen is put back.
const stop = async (status = 0) => {
  standIn.off('exit', ended)
  standIn.kill('SIGTERM')
  await api('setScreenEnabled', { enabled: screen.enabled }).catch(() => {})
  process.exit(status)
}
for (const signal of ['SIGINT', 'SIGTERM']) process.on(signal, () => stop())
// A setup that fails leaves nothing behind either.
process.on('uncaughtException', (error) => { console.error(error); stop(1) })
standIn.once('exit', ended)
// Ready once the host has the stand-in's display: the phone's viewer opens on it.
for await (const line of createInterface({ input: standIn.stdout })) if (line === 'ready') break
for (let tries = 0; !(await api('hello')).screen.connected; tries += 1) {
  if (tries > 50) throw new Error('the host never saw the stand-in screen helper')
  await new Promise((done) => setTimeout(done, 200))
}
console.log('ready')
