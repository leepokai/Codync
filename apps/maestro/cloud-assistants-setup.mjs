// The computer's side of `cloud-assistants.yaml`: a stand-in for the Codync cloud, holding the account's two assistant
// apps (ChatGPT and Claude), which it lists, renames and forgets as cloud/ does, and a bot on
// host/tests/fixtures/team_agent.py whose letter waits for ChatGPT. No account and no real cloud: the stand-in says the
// computer is in no account, so the phone stays paired, and the host takes the assistants it lists all the same.
//   node apps/maestro/cloud-assistants-setup.mjs <sandbox port> "$(cat ~/.codync-dev-<sandbox name>/token)" ~/.codync-dev-<sandbox name> &
// The host must be one whose cloud is the stand-in's address, http://127.0.0.1:<sandbox port + 20000>
// (tools/ci-e2e-host.sh; on a sandbox `CODYNC_CLOUD_URL=<address> npm run dev -- --cdp --cloud`): the address can't be
// changed while it runs, since one saved in Settings is a private relay, which has no assistants. A host whose cloud is
// off names no address, and turning it on to see would save the switch and register the computer with whatever cloud it
// has, so there the address is the `cloudUrl` CI's host has in its sandbox.json. On any other host the script says
// `not here: <why>` and changes nothing.
// The flow renames one and forgets the other, so it asks for them afresh first (`POST /seed`): each phone, and each
// try, starts from both.
import { once } from 'node:events'
import { readFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { join, resolve } from 'node:path'
import { until } from '../../tools/until.mjs'
import { api, home, leavingNothing, port } from './setup-host.mjs'

const standInPort = Number(port) + 20000
const url = `http://127.0.0.1:${standInPort}`
const agent = resolve(import.meta.dirname, '../../host/tests/fixtures/team_agent.py')
const account = () => [
  { clientId: 'https://chatgpt.com/oauth/e2e/client.json', address: 'chatgpt', label: 'ChatGPT', domain: 'chatgpt.com', family: 'chatgpt', lastSeenAt: Date.now() },
  { clientId: 'https://claude.ai/oauth/mcp-oauth-client-metadata', address: 'claude', label: 'Claude', domain: 'claude.ai', family: 'claude', lastSeenAt: Date.now() },
]

let assistants = account()
/** The seeding under way or done since a phone last changed an assistant. */
let seeded = null
let botId = null

const notHere = (why) => {
  console.log(`not here: ${why}`)
  process.exit(0)
}
const needs = `the host's cloud must be the stand-in at ${url}, and on (CODYNC_CLOUD_URL=${url} npm run dev -- --cdp --cloud)`
const cloudBefore = await api('cloudStatus')
const cloudUrl = cloudBefore.enabled ? cloudBefore.url : JSON.parse(readFileSync(join(home, 'sandbox.json'), 'utf8')).cloudUrl
if (cloudUrl !== url) notHere(needs)

const { computerId } = await api('hello')
const routes = {
  'POST /v1/host/register': () => ({ computerId }),
  'GET /v1/host/state': () => ({ owner: null, grants: [], requests: [], assistants }),
  'POST /v1/host/assistants/rename': ({ clientId, name }) => {
    seeded = null
    const assistant = assistants.find((a) => a.clientId === clientId)
    // As cloud/src/assistant-clients.ts makes an address: in lowercase, words joined by a hyphen.
    assistant.address = name.trim().toLowerCase().replace(/\s+/g, '-')
    return { assistant }
  },
  'POST /v1/host/assistants/forget': ({ clientId }) => {
    seeded = null
    assistants = assistants.filter((a) => a.clientId !== clientId)
    return {}
  },
  // For the flow: whether both assistants and the letter are there. Asked again until they are, as Maestro gives up on
  // a request that takes long.
  'POST /seed': async () => {
    seeded ??= seed()
    // sleep-ok: the longest one answer is held; the race ends the moment the seeding does.
    const held = new Promise((done) => setTimeout(done, 5000, false))
    try {
      return { ready: await Promise.race([seeded.then(() => true), held]) }
    } catch (error) {
      seeded = null // The next try starts over.
      throw error
    }
  },
}
const server = createServer(async (req, res) => {
  const answer = (status, body) => res.writeHead(status, { 'content-type': 'application/json' }).end(JSON.stringify(body))
  const route = routes[`${req.method} ${req.url}`]
  if (!route) return answer(404, { error: { code: 'not_found', message: `The stand-in cloud has no ${req.method} ${req.url}.` } })
  try {
    const body = (await req.toArray()).join('')
    answer(200, await route(body ? JSON.parse(body) : {}))
  } catch (error) {
    answer(500, { error: { code: 'internal', message: error.message } })
  }
})

const listed = async () => (await api('networkView')).cloudAssistants ?? []

/** Puts both assistants on the host, with one letter waiting for ChatGPT. */
async function seed() {
  assistants = account()
  // The host reads the account's state anew: at once on the first connection, else once the last one has wound down
  // (10 s: MOVE_GRACE, host/src/remote/relay.rs).
  await api('setCloud', { enabled: true })
  const chatgpt = async () => {
    const rows = await listed()
    return rows.some((a) => a.address === 'claude') && rows.find((a) => a.address === 'chatgpt')
  }
  const row = await until(chatgpt, { timeout: 60_000, what: 'both assistants on the host' })
  if (row.unread) return
  await api('send', { botId, text: 'TRY chatgpt@cloud A letter for the assistant' })
  await until(async () => (await chatgpt()).unread === 1, { timeout: 60_000, what: "the bot's letter waiting for ChatGPT" })
}

leavingNothing(async () => {
  if (botId) {
    await api('stop', { botId }).catch(() => {})
    await api('deleteBot', { botId }).catch(() => {})
  }
  // Off the host too, with their letters.
  for (const { clientId } of await listed().catch(() => [])) await api('forgetAssistant', { clientId }).catch(() => {})
  await api('setCloud', { enabled: cloudBefore.enabled }).catch(() => {})
})

// Listening first, so a host turned on by the seeding finds it.
server.listen(standInPort, '127.0.0.1')
await Promise.race([once(server, 'listening'), once(server, 'error').then(([error]) => notHere(`${needs}; port ${standInPort}: ${error.code}`))])
const { bot } = await api('createBot', {
  name: 'Cloud mail', backend: 'custom', command: `python3 -X utf8 -u '${agent}'`, connectors: [], skills: [], notify: false,
})
botId = bot.id
seeded = seed()
await seeded
console.log(`-e STAND_IN_CLOUD=${url}`)
