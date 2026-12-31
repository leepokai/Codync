// The computers' side of `groups-across.yaml`: a second host, `laptop`, in one network and one account with the sandbox's,
// and a bot on each on host/tests/fixtures/team_agent.py: Ada on the sandbox, Rex on laptop. Both hosts are the
// sandbox's own build and use its own local cloud, so on a sandbox without one (`npm run dev -- --cdp --local-cloud`), or
// before the phone's account has its computer (`npm run phone-account`, then **Add to account** in its window), it says
// `not here: <why>` and changes nothing. CI's host (tools/ci-e2e-host.sh) has a cloud address nothing answers at: there
// both hosts are given what a cloud would have told them, as host/tests/network_groups_e2e.rs does, and its phone, in no
// account, stays paired.
//   node apps/maestro/groups-across-setup.mjs <sandbox port> "$(cat ~/.codync-dev-<sandbox name>/token)" ~/.codync-dev-<sandbox name> &
// The flow tells it what happens on laptop: a group made there (`/group`), Rex let into one (`/allow`), turned off
// (`/quit`) and on (`/restart`). `/away` answers once the sandbox's host lists laptop as away.
import { createPrivateKey, createPublicKey } from 'node:crypto'
import { existsSync, readFileSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { join, resolve } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { until } from '../../tools/until.mjs'
import { fixtureCommand } from '../desktop/e2e/fixture-command.ts'
import { binaryOn, localD1 } from '../desktop/e2e/host-process.ts'
import { secondHost } from '../desktop/e2e/second-host.ts'
import { api, home, leavingNothing, port } from './setup-host.mjs'

const agent = resolve(import.meta.dirname, '../../host/tests/fixtures/team_agent.py')
const d1 = (sql) => localD1(resolve(import.meta.dirname, '../../cloud'), home, sql)
const run = Math.random().toString(36).slice(2, 6)
const notHere = (why) => {
  console.log(`not here: ${why}`)
  process.exit(0)
}
const { computerId } = await api('hello')
const record = join(home, 'cloud/local-cloud.json')
const account = existsSync(record) ? onLocalCloud(JSON.parse(readFileSync(record, 'utf8'))) : withoutCloud()

const undo = []
leavingNothing(async () => {
  for (const step of undo.reverse()) await step().catch((error) => console.error(error))
})

const laptop = await secondHost(binaryOn(port), account.env)
undo.push(laptop.stop)
await until(laptop.answers, { timeout: 30_000, what: 'laptop answering' })
await account.takes?.()

await laptop.call('networkCreate', { name: 'laptop', connector: 'private' })
const { invite } = await laptop.call('networkInvite')
const before = new Set((await api('networkStatus')).networks.map((n) => n.id))
await api('networkJoin', { invite, name: 'desk', connector: 'private' })
const network = (await api('networkStatus')).networks.find((n) => !before.has(n.id)).id
undo.push(() => api('networkLeave', { network }))
await account.knows?.(network, (await laptop.call('networkStatus')).networks[0].id)

// A mode for each level another computer's rules can hold it to, and one answer to whatever it is asked.
const modes = { currentModeId: 'bypassPermissions', availableModes: [{ id: 'bypassPermissions', name: 'Bypass' }, { id: 'default', name: 'Default' }] }
const make = async (call, name, says) => {
  const { bot } = await call('createBot', { name: `${name}${run}`, backend: 'custom', command: `${fixtureCommand(agent)} '--says=${says}'`, connectors: [], skills: [], notify: false })
  writeFileSync(join(bot.cwd, 'modes.json'), JSON.stringify({ modes }))
  return bot
}
const ada = await make(api, 'Ada', 'The release notes are left.')
undo.push(() => api('deleteBot', { botId: ada.id }))
// The groups the phone made with Ada, and what laptop's let her into.
undo.push(async () => {
  const db = new DatabaseSync(join(home, 'codync.db'), { readOnly: true, timeout: 10_000 })
  const groups = db.prepare("SELECT id FROM bots WHERE deleted = 0 AND json_extract(config, '$.kind') = 'group' AND instr(json_extract(config, '$.members'), ?)").all(ada.id)
  db.close()
  for (const { id } of groups) await api('deleteBot', { botId: id })
})
const rex = await make(laptop.call, 'Rex', 'I looked at the login.')

const offered = async (call, name) => (await call('groupBots')).bots.find((b) => b.name === name)?.id
const adaThere = await until(async () => {
  const [here, there] = [await offered(api, rex.name), await offered(laptop.call, ada.name)]
  if (here && there) return there
  await account.again?.()
  return null
}, { timeout: 90_000, every: 3000, what: "each other's bots offered" })

const routes = {
  '/group': async () => {
    const { bot } = await laptop.call('createBot', { name: `Team ${run}`, kind: 'group', members: [rex.id], remoteMembers: [{ id: adaThere }] })
    return bot
  },
  '/allow': async () => {
    const { entries } = await laptop.call('history', { botId: rex.id })
    const card = entries.find((e) => e.kind === 'permission' && e.data.status === 'pending')
    if (card) await laptop.call('respondPermission', { entryId: card.id, optionId: 'allow' })
    return { ready: Boolean(card) }
  },
  '/quit': async () => laptop.quit().then(() => ({})),
  // Only once a call to laptop gave up, up to a minute after it quit: a group of its reads as away before that.
  '/away': async () => {
    const online = async () => (await api('groupBots')).bots.some((b) => b.name === rex.name && b.online)
    await until(async () => !(await online()), { timeout: 90_000, every: 500, what: 'laptop listed as away' })
    return {}
  },
  '/restart': async () => (laptop.restart(), {}),
}
const server = createServer(async (req, res) => {
  const answer = (status, body) => res.writeHead(status, { 'content-type': 'application/json' }).end(JSON.stringify(body))
  try {
    const route = routes[req.url]
    answer(route ? 200 : 404, route ? await route() : {})
  } catch (error) {
    answer(500, { error: error.message })
  }
})
await new Promise((listening) => server.listen(0, '127.0.0.1', listening))
console.log(`-e LAPTOP=http://127.0.0.1:${server.address().port} -e ADA=${ada.name} -e REX=${rex.name} -e RUN=${run}`)

/** The sandbox's own local cloud, where laptop is put in the account the sandbox's computer is in. */
function onLocalCloud({ url, certPub }) {
  const computers = () => d1('SELECT id, owner_user_id AS owner FROM computers')
  const known = computers()
  const owner = known.find((c) => c.id === computerId)?.owner
  if (!owner) notHere("the sandbox's computer is in no account yet (npm run phone-account, then Add to account in its window)")
  return {
    env: { CODYNC_CLOUD_URL: url, CODYNC_DEVICE_CERT_KEY: certPub },
    takes: async () => {
      const enrolled = await until(() => computers().find((c) => !known.some((k) => k.id === c.id)), { timeout: 30_000, every: 1000, what: 'laptop on the cloud' })
      undo.push(async () => d1(`UPDATE computers SET owner_user_id = NULL WHERE id = '${enrolled.id}'`))
      d1(`UPDATE computers SET owner_user_id = '${owner}', claimed_at = ${Date.now()} WHERE id = '${enrolled.id}'`)
    },
    // A new connection pulls the account's keys at once; each computer sent its own as it joined the network.
    again: async () => {
      for (const enabled of [false, true]) await Promise.all([api('setCloud', { enabled }), laptop.call('setCloud', { enabled })])
    },
  }
}

/** CI's host: both are given the account and each other's network key, which hold while their cloud doesn't answer. */
function withoutCloud() {
  const sandbox = join(home, 'sandbox.json')
  const url = `http://127.0.0.1:${Number(port) + 20000}`
  const { cloudUrl } = existsSync(sandbox) ? JSON.parse(readFileSync(sandbox, 'utf8')) : {}
  if (cloudUrl !== url) notHere('the sandbox needs its own local cloud (npm run dev -- --cdp --local-cloud)')
  const here = (run) => {
    const db = new DatabaseSync(join(home, 'codync.db'), { timeout: 10_000 })
    try {
      run(db)
    } finally {
      db.close()
    }
  }
  const kept = ['account_owner', 'account_network_keys']
  const write = (other) => (db) => [{ userId: 'user_e2e' }, [other]].forEach((value, i) => {
    db.prepare('INSERT OR REPLACE INTO kv (k, v) VALUES (?, ?)').run(kept[i], JSON.stringify(value))
  })
  return {
    env: { CODYNC_CLOUD_URL: url },
    knows: async (network, there) => {
      const { enabled } = await api('cloudStatus')
      undo.push(async () => {
        await api('setCloud', { enabled })
        here((db) => kept.forEach((key) => db.prepare('DELETE FROM kv WHERE k = ?').run(key)))
      })
      here(write(networkKey(laptop.home, there)))
      laptop.store(write(networkKey(home, network)))
      await api('setCloud', { enabled: true })
    },
  }
}

/** The public key, in hex, that the host with data in `folder` goes by in its `network`. */
function networkKey(folder, network) {
  // PKCS #8's header for an Ed25519 key, before the secret's 32 bytes.
  const der = Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), readFileSync(join(folder, network, 'secret.key'))])
  const { x } = createPublicKey(createPrivateKey({ key: der, format: 'der', type: 'pkcs8' })).export({ format: 'jwk' })
  return Buffer.from(x, 'base64url').toString('hex')
}
