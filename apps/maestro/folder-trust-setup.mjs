// The computer's side of `folder-trust.yaml`: puts the stand-in cursor-agent (host/tests/fixtures/trust_agent.py, which
// refuses a folder it wasn't told to trust, the way cursor-agent 2026.12.15 does) first on the sandbox host's search
// path (host/tests/fixtures/bin, `npm run dev -- --cdp`), makes a Cursor bot for each phone and sends it a message, so
// each chat holds a folder trust card. A flow's script can't write the stand-in, so this runs before the Maestro run
// and stays up; Ctrl-C deletes the bots and the stand-in.
//   node apps/maestro/folder-trust-setup.mjs <sandbox port> "$(cat ~/.codync-dev-<sandbox name>/token)" &
import { chmodSync, rmSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { until } from '../../tools/until.mjs'

const [port, token] = process.argv.slice(2)
const root = resolve(import.meta.dirname, '../..')
const standIn = join(root, 'host/tests/fixtures/bin/cursor-agent')
const api = async (method, body) => {
  const res = await fetch(`http://127.0.0.1:${port}/api/${method}`, {
    method: 'POST',
    headers: { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
  if (!res.ok) throw new Error(`${method}: ${res.status} ${await res.text()}`)
  return res.json()
}
const made = []
const cleanUp = async () => {
  for (const botId of made) await api('deleteBot', { botId }).catch(() => {})
  rmSync(standIn, { force: true })
}
for (const signal of ['SIGINT', 'SIGTERM']) process.on(signal, () => cleanUp().then(() => process.exit(0)))
// A setup that fails leaves nothing behind either.
process.on('uncaughtException', (error) => { console.error(error); cleanUp().then(() => process.exit(1)) })

writeFileSync(standIn, `#!/bin/sh\nexec python3 -X utf8 -u '${join(root, 'host/tests/fixtures/trust_agent.py')}' "$@"\n`)
chmodSync(standIn, 0o755)
// The flow opens "Trust ios" / "Trust android" by the phone's platform.
for (const platform of ['ios', 'android']) {
  const { bot } = await api('createBot', { name: `Trust ${platform}`, backend: 'cursor', connectors: [], skills: [], notify: false })
  made.push(bot.id)
  await api('send', { botId: bot.id, text: 'Hello' })
  const card = async () => (await api('history', { botId: bot.id, limit: 50 })).entries
    .some((e) => e.data.connectionRequest?.kind === 'folderTrust')
  await until(card, { timeout: 60_000, what: `the folder trust card for ${platform}` })
}
console.log('ready')
// Stay up until Ctrl-C, whose handler deletes the bots and the stand-in.
setInterval(() => {}, 1 << 30)
