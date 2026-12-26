// The computer's side of `chain-continue.yaml`: for each phone, two bots on host/tests/fixtures/team_agent.py hand a
// chain back and forth (each folder's handoff.json names the other), past the 8 handoffs that once stopped it, until
// the first bot's agent (Claude Code, the scripted agent standing in) nears its usage limit, which leaves a Continue
// notice in the first bot's chat. The agent reads handoff.json from its folder, which a flow's script can't
// write, so this runs before the Maestro run and stays up; Ctrl-C deletes the bots and their folders.
//   node apps/maestro/chain-continue-setup.mjs <sandbox port> "$(cat ~/.codync-dev-<sandbox name>/token)" &
// Once it prints the `-e CHAIN_IOS=… -e CHAIN_ANDROID=…` line, pass that to the Maestro run.
import { existsSync, readFileSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { until } from '../../tools/until.mjs'
import { api, leavingNothing, port, token } from './setup-host.mjs'

const agent = resolve(import.meta.dirname, '../../host/tests/fixtures/team_agent.py')
const made = []
const bot = async (name, backend) => {
  const { bot } = await api('createBot', {
    name, backend, command: `python3 -X utf8 -u '${agent}'`, connectors: [], skills: [], notify: false,
  })
  made.push(bot.id)
  return bot
}
// Claude Code's status line: `percent` of its five-hour window used, for an hour more.
const claudeUsage = async (percent) => {
  const resets_at = Math.floor(Date.now() / 1000) + 3600
  const res = await fetch(`http://127.0.0.1:${port}/ingest/statusline`, {
    method: 'POST',
    headers: { Authorization: `Bearer ${token}` },
    body: JSON.stringify({ rate_limits: { five_hour: { used_percentage: percent, resets_at } } }),
  })
  if (!res.ok) throw new Error(`statusline: ${res.status}`)
}
leavingNothing(async () => {
  await claudeUsage(0).catch(() => {})
  for (const botId of made) {
    await api('stop', { botId }).catch(() => {})
    await api('deleteBot', { botId }).catch(() => {})
  }
})

// A reading left by an earlier run that never cleaned up (it lasts an hour) would pause the chain at once.
await claudeUsage(0)
// The flow opens "Chain ios" / "Chain android" by the phone's platform.
const ids = {}
for (const platform of ['ios', 'android']) {
  const first = await bot(`Chain ${platform}`, 'claude')
  // The usage brake is off unless the user turns it on.
  await api('updateBot', { id: first.id, pauseNearLimit: true })
  const second = await bot(`Chain ${platform} peer`, 'custom')
  writeFileSync(join(first.cwd, 'handoff.json'), JSON.stringify({ target: second.id }))
  writeFileSync(join(second.cwd, 'handoff.json'), JSON.stringify({ target: first.id }))
  ids[platform] = first.id
  await api('send', { botId: first.id, text: 'CHAIN' })
  const history = async () => (await api('history', { botId: first.id, limit: 200 })).entries
  // Counted by what the first one's agent was prompted with: the whole chain is one capsule.
  const prompts = join(first.cwd, 'prompts.jsonl')
  const handoffs = () => (existsSync(prompts) ? readFileSync(prompts, 'utf8').trim().split('\n').length : 0)
  const stalled = async (what) => {
    console.error((await history()).slice(-6).map((e) => JSON.stringify({ kind: e.kind, ...e.data }).slice(0, 300)).join('\n'))
    throw new Error(`${what} (${handoffs()} of 10 handoffs)`)
  }
  // No hop limit: the first chain runs past 8 handoffs each way before the usage reading pauses it.
  if (platform === 'ios') await until(async () => handoffs() > 10, { timeout: 120_000, what: 'the chain reaching 10 handoffs' }).catch(() => stalled('the chain stopped'))
  await claudeUsage(95)
  await until(async () => (await history()).some((e) => e.data.continueChain === true), { timeout: 60_000, what: `the Continue notice for ${platform}` })
}
console.log(`-e CHAIN_IOS=${ids.ios} -e CHAIN_ANDROID=${ids.android}`)
// Stay up until Ctrl-C, whose handler deletes the bots and clears the usage reading.
setInterval(() => {}, 1 << 30)
