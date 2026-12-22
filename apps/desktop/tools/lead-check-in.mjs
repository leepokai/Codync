// Pauses the *Check in* the host gives its lead bot (docs/features/lead-bot.md) in a sandbox: its bots run on this
// computer's own agent logins, so a run nobody asked for would spend their quota twice a day. `dev.mjs` runs it at
// every start, since a sandbox folder from an earlier run may have it on.
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'

/** Pauses the lead's *Check in* on the sandbox host on `port` (data in `home`) as soon as the host has made it, which it
 *  does some time after it starts, and stops a run of it under way. Another routine of that name stays on.
 *  Resolves to whether it was on. */
export async function pauseCheckIn({ port, home }) {
  const host = connect(port, readFileSync(join(home, 'token'), 'utf8').trim())
  const { botId, id, enabled } = keptCheckIn(home) ?? (await newCheckIn(host))
  if (!enabled) return false
  await host.call('setRoutineEnabled', { botId, id, enabled: false })
  // A run that came due while the sandbox was off started with the host.
  const stopRuns = async () => {
    for (const run of await liveRuns(host, botId, id)) await host.call('stopWork', { botId, taskId: run.id })
  }
  // The host refuses to stop a run that has just ended by itself: the second time it isn't among them.
  await stopRuns().catch(stopRuns)
  return true
}

/** The *Check in* the host has made, by the id it keeps of it: the user may have renamed it, or made another bot the
 *  lead, which leaves it with the first one. Null before the host made it; a deleted one is off. */
function keptCheckIn(home) {
  const store = new DatabaseSync(join(home, 'codync.db'), { readOnly: true })
  try {
    const kept = (key) => store.prepare('SELECT v FROM kv WHERE k = ?').get(key)?.v
    const id = kept('lead.checkIn')
    if (!id) return null
    return JSON.parse(kept('routines.v1')).routines.find((routine) => routine.id === id) ?? { enabled: false }
  } finally {
    store.close()
  }
}

/** The *Check in* of a lead the host is yet to make, its first routine: it makes the bot, then the routine with a line
 *  in the bot's chat. */
async function newCheckIn(host) {
  let lead = null
  for await (const { type, bot, entry } of host.events()) {
    // The stream skipped some events: read it from the start again.
    if (type === 'resync') return newCheckIn(host)
    if (type === 'bot' && bot.lead && !bot.deleted && bot.id !== lead) lead = bot.id
    else if (type !== 'entry' || entry.botId !== lead || !entry.data.routineId) continue
    const { routines: [checkIn] } = await host.call('routines', { botId: lead })
    if (checkIn) return checkIn
  }
}

/** The bot's tasks that are runs of its routine `id` under way. */
async function liveRuns(host, botId, id) {
  for await (const { type, bot } of host.events()) {
    if (type === 'bot' && bot.id === botId) return bot.work.filter((task) => task.source?.id === id && ['working', 'needsYou'].includes(task.status))
  }
}

/** The host's API on loopback. */
function connect(port, token) {
  const request = async (path, options) => {
    const response = await fetch(`http://127.0.0.1:${port}${path}`, { ...options, headers: { Authorization: `Bearer ${token}`, 'Content-Type': 'application/json' } })
    if (!response.ok) throw new Error(`${path} answered ${response.status}: ${await response.text()}`)
    return response
  }
  return {
    call: (method, body) => request(`/api/${method}`, { method: 'POST', body: JSON.stringify(body) }).then((r) => r.json()),
    /** Every bot and its latest entries, then each change as it happens; throws when the host closes the stream. */
    async *events() {
      const { body } = await request('/events?since=0')
      let rest = ''
      for await (const text of body.pipeThrough(new TextDecoderStream())) {
        const lines = (rest + text).split('\n')
        rest = lines.pop()
        for (const line of lines) if (line.startsWith('data:')) yield JSON.parse(line.slice('data:'.length))
      }
      throw new Error('the host closed its event stream')
    },
  }
}
