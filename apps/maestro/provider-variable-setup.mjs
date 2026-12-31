// The computer's side of `provider-variable.yaml`: puts a stand-in `opencode` first on the sandbox host's search path
// (host/tests/fixtures/bin, `npm run dev -- --cdp`), the scripted relay_agent.py named after the key it was given (`own`
// without one), adds a login profile of it with a key that works and one whose key is refused, and makes a bot for each
// phone whose OpenCode config reads that key from a variable. A flow's script can't write files, so this runs before the
// Maestro run and stays up; Ctrl-C deletes the bots, the login profiles and the stand-in.
//   node apps/maestro/provider-variable-setup.mjs <sandbox port> "$(cat ~/.codync-dev-<sandbox name>/token)" &
import { chmodSync, rmSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { until } from '../../tools/until.mjs'
import { api, leavingNothing } from './setup-host.mjs'

const fixtures = resolve(import.meta.dirname, '../../host/tests/fixtures')
const standIn = join(fixtures, 'bin/opencode')
const KEY = 'MAESTRO_GATEWAY_KEY'
// What OpenCode answers when a provider refuses the key it got, or that it got none.
const REFUSED = { code: -32000, message: 'Authentication required: provider authentication required' }
const bots = []
const logins = []
leavingNothing(async () => {
  for (const botId of bots) await api('deleteBot', { botId }).catch(() => {})
  for (const loginProfile of logins) await api('removeLoginProfile', { loginProfile }).catch(() => {})
  rmSync(standIn, { force: true })
})

writeFileSync(standIn, `#!/bin/sh\nexec python3 -X utf8 -u '${join(fixtures, 'relay_agent.py')}' "\${${KEY}:-own}"\n`)
chmodSync(standIn, 0o755)
// Never the OpenCode this computer has.
const played = async () => (await api('hello')).backends.find((b) => b.id === 'opencode')?.path === standIn
await until(played, { timeout: 30_000, what: 'the stand-in OpenCode on the host' })

for (const [name, key] of [['Right key', 'valid'], ['Wrong key', 'wrong']]) {
  const { loginProfile: { id } } = await api('addLoginProfile', { backend: 'opencode', kind: 'apiKey' })
  logins.push(id)
  await api('setLoginProfileKeys', { loginProfile: id, vars: { [KEY]: key } })
  await api('renameLoginProfile', { backend: 'opencode', loginProfile: id, name })
}
// The flow opens "Provider variable ios" / "Provider variable android" by the phone's platform.
for (const platform of ['ios', 'android']) {
  // A model of this run's own: the last run's refused one may still rest.
  const model = `gateway/glm-${Date.now()}`
  const { bot } = await api('createBot', {
    name: `Provider variable ${platform}`, backend: 'opencode', model, connectors: [], skills: [], notify: false, fallbacks: [],
  })
  bots.push(bot.id)
  writeFileSync(join(bot.cwd, 'opencode.json'), JSON.stringify({ provider: { gateway: { options: { apiKey: `{env:${KEY}}` } } } }))
  for (const name of ['own', 'wrong']) writeFileSync(join(bot.cwd, `${name}.error.json`), JSON.stringify(REFUSED))
  // The flow picks each login on its default model, which this makes the same one.
  for (const name of ['own', 'valid', 'wrong']) writeFileSync(join(bot.cwd, `${name}.models`), model)
}
console.log('ready')
// Stay up until the runner stops it.
setInterval(() => {}, 1 << 30)
