import { app, BrowserWindow, ipcMain, type WebContents } from 'electron'
import { createHash, randomBytes } from 'node:crypto'
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { isAttended, onAttention } from './attention'
import { readSealed, writeSealed } from './sealed-file'
import { computerIdRaw, privateKey, rawPublic, type DeviceKey } from './channel/crypto.ts'
import { RelayChannel, unreachable, type ChannelError, type ChannelSetup, type Socket } from './channel/relay-channel.ts'
import { channelUrl, isPairLink, parsePairLink, type PairedComputer } from '../shared/pair-link'

// Computers this app reaches from a `codync://pair` link, over the computer's own address and no account: the same
// end-to-end encrypted channel and pairing flow the phones use (`docs/reference/remote-relay.md` §6–§7), on the
// `GET /channel?v=1` socket `host/src/remote/channel.rs` serves to phones. One `RelayChannel` per saved computer,
// dialed against the address that answers first, with the app's own sealed device key.

/** How long one address may take to complete the handshake before another wins. */
const DIAL_BUDGET = 6_000

interface SavedRemote extends PairedComputer {
  /** The device key's public half when it was paired, shown in Settings. */
  device?: string | null
}

const computersFile = () => join(app.getPath('userData'), 'remote-computers.json')
const keyFile = () => join(app.getPath('userData'), 'remote-device.bin')

export function readRemotes(): SavedRemote[] {
  try {
    const saved: unknown = JSON.parse(readFileSync(computersFile(), 'utf8'))
    if (!Array.isArray(saved)) return []
    return saved.filter(
      (c): c is SavedRemote =>
        !!c && typeof c.id === 'string' && typeof c.signKey === 'string' && Array.isArray(c.urls),
    )
  } catch {
    return []
  }
}

function writeRemotes(list: SavedRemote[]) {
  try {
    mkdirSync(dirname(computersFile()), { recursive: true })
    writeFileSync(computersFile(), JSON.stringify(list))
  } catch (error) {
    console.error('remote computers: could not save', error)
  }
}

/** The sealed Ed25519 device key: this app's identity to every computer it paired with. */
async function device(): Promise<DeviceKey> {
  // Sealed and unsealed forms both store base64url text (see `sealed-file.ts`): reading the fallback's bytes as a seed
  // would fail the 32-byte check and replace the key, and every computer would see a new, unapproved device.
  const stored = await readSealed(keyFile(), 'the remote device key')
  const seed = stored === null ? null : Buffer.from(stored, 'base64url')
  let raw = seed !== null && seed.length === 32 ? seed : randomBytes(32)
  if (seed === null || seed.length !== 32) await writeSealed(keyFile(), raw.toString('base64url'))
  const key = privateKey(raw)
  return { key, pub: rawPublic(key) }
}

/** The platform the host records for the device it lets in (`read_identity` accepts macos, ios, android). */
const platform = () => (process.platform === 'darwin' ? 'macos' : 'android')

const channels = new Map<string, RelayChannel>()
const opening = new Map<string, Promise<RelayChannel>>()
const streams = new Map<string, () => void>()

/** `http://host:port` → the host's direct channel socket. */
function socketFor(address: string): Socket | null {
  const url = channelUrl(address)
  return url === null ? null : (new WebSocket(url) as unknown as Socket)
}

/**
 * A channel on whichever of the computer's addresses answers first. `dial` runs again on every reconnect, so a
 * Wi-Fi address that went away hands the next attempt to NetBird or Tailscale instead of pinning the dead one.
 * A pairing dials one address at a time: each attempt that reaches the host asks its user, so racing would ask twice.
 */
function channelFor(computer: SavedRemote, deviceKey: DeviceKey, options: { pairing?: boolean; address?: string } = {}) {
  const addresses = options.address ? [options.address] : computer.urls
  const setup: ChannelSetup = {
    computerId: computer.id,
    signKey: computer.signKey,
    device: deviceKey,
    route: 'direct',
    pairing: options.pairing,
    dial: () => {
      const socket = socketFor(addresses[0] ?? '')
      if (!socket) throw { status: 0, message: "This computer's address isn't usable." } satisfies ChannelError
      return socket
    },
    onRefused: () => {
      if (channels.get(computer.id)?.signKey === computer.signKey) channels.delete(computer.id)
    },
    onPresence: () => {},
  }
  return { setup, addresses }
}

/** The first address that completes the handshake wins; the sockets of the rest are closed as they arrive. */
async function firstAnswering(computer: SavedRemote, deviceKey: DeviceKey): Promise<RelayChannel> {
  const attempts = computer.urls.map((address) => {
    const { setup } = channelFor(computer, deviceKey, { address })
    const channel = new RelayChannel(setup)
    return new Promise<{ channel: RelayChannel } | { error: ChannelError }>((resolve) => {
      const timer = setTimeout(() => resolve({ error: { status: 0, message: "Can't reach your computer." } }), DIAL_BUDGET)
      channel.call('hello', {}, DIAL_BUDGET).then(
        () => {
          clearTimeout(timer)
          resolve({ channel })
        },
        (error: ChannelError) => {
          clearTimeout(timer)
          resolve({ error })
        },
      )
    })
  })
  let decided = false
  return new Promise((resolve, reject) => {
    let left = attempts.length
    let firstError: ChannelError | null = null
    for (const attempt of attempts) {
      void attempt.then((result) => {
        if (decided) {
          if ('channel' in result) result.channel.close()
          return
        }
        if ('channel' in result) {
          decided = true
          resolve(result.channel)
          for (const other of attempts) {
            void other.then((o) => {
              if ('channel' in o && o.channel !== result.channel) o.channel.close()
            })
          }
          return
        }
        firstError ??= result.error
        if (--left === 0) {
          decided = true
          reject(firstError ?? unreachable())
        }
      })
    }
  })
}

/** Keeps the addresses a connected computer reports, so a moved NetBird/LAN address is learned without pairing again. */
function rememberUrls(computerId: string, hello: unknown) {
  if (!hello || typeof hello !== 'object' || !('urls' in hello)) return
  const urls = hello.urls
  if (!Array.isArray(urls)) return
  const valid = urls.filter((u): u is string => typeof u === 'string' && /^https?:\/\//.test(u))
  if (valid.length === 0) return
  const list = readRemotes()
  const saved = list.find((c) => c.id === computerId)
  if (!saved || JSON.stringify(saved.urls) === JSON.stringify(valid)) return
  writeRemotes(list.map((c) => (c.id === computerId ? { ...c, urls: valid } : c)))
  broadcast()
}

function broadcast() {
  const list = readRemotes().map(publicRemote)
  for (const w of BrowserWindow.getAllWindows()) if (!w.isDestroyed()) w.webContents.send('remote:change', list)
}

const publicRemote = ({ id, name, signKey, urls, cloud, device }: SavedRemote) => ({ id, name, signKey, urls, cloud, boxKey: null, device })

/** One channel per saved computer: every call and stream the renderer starts at once waits on one dial. */
function remoteChannel(computerId: string): Promise<RelayChannel> {
  const existing = channels.get(computerId)
  if (existing) return Promise.resolve(existing)
  const inFlight = opening.get(computerId)
  if (inFlight) return inFlight
  const computer = readRemotes().find((c) => c.id === computerId)
  if (!computer) return Promise.reject({ status: 0, message: "This computer isn't saved anymore. Pair it again." } satisfies ChannelError)
  const promise = device()
    .then((deviceKey) => firstAnswering(computer, deviceKey))
    .then((channel) => {
      channel.setAttended(isAttended())
      channels.set(computerId, channel)
      void channel.call('hello', {}, 15_000).then((hello) => rememberUrls(computerId, hello), () => {})
      return channel
    })
    .finally(() => {
      if (opening.get(computerId) === promise) opening.delete(computerId)
    })
  opening.set(computerId, promise)
  return promise
}

function closeAll() {
  for (const stop of streams.values()) stop()
  streams.clear()
  for (const channel of channels.values()) channel.close()
  channels.clear()
}

/** `/events?since&client` and `/term/{id}`, the loopback stream paths, as channel subscriptions (§6.5). */
function subscription(path: string): { sub: 'events' | 'term'; body: unknown } | null {
  const url = new URL(path, 'http://host')
  if (url.pathname === '/events') return { sub: 'events', body: { since: Number(url.searchParams.get('since') ?? 0), client: url.searchParams.get('client') ?? 'desktop' } }
  const term = /^\/term\/([^/]+)$/.exec(url.pathname)
  return term ? { sub: 'term', body: { term: decodeURIComponent(term[1]!) } } : null
}

function openStream(sender: WebContents, id: string, computerId: string, path: string) {
  // Each page numbers its streams from 1, and a reload's page is a new sender: the key carries the sender so an old
  // subscription can't answer for a new page's stream with the same number.
  const key = `${sender.id}:${id}`
  const send = (channel: string, payload: unknown) => {
    if (!sender.isDestroyed()) sender.send(channel, id, payload)
  }
  const end = (error: ChannelError | null) => {
    if (!streams.delete(key)) return
    send('host:stream:end', error)
  }
  const sub = subscription(path)
  if (!sub) return send('host:stream:end', { status: 404, message: 'Not found' })
  let stop: (() => void) | null = null
  streams.set(key, () => stop?.())
  remoteChannel(computerId).then((channel) => {
    if (!streams.has(key)) return
    stop = channel.subscribe(sub.sub, sub.body, (event) => send('host:stream:data', JSON.stringify(event)), end)
  }, end)
}

/** Proves a link's one-time code to the computer and keeps its keys and addresses; the code is never saved. */
async function addRemote(link: string): Promise<ReturnType<typeof publicRemote>> {
  const parsed = parsePairLink(String(link))
  if (!parsed) throw new Error("That isn't a Codync pairing link.")
  const { computer, code } = parsed
  // `id` is the signing key's fingerprint; a link whose halves disagree is a forgery or a corruption, and dialing it
  // would hand the one-time code to whatever answers.
  if (computerIdRaw(Buffer.from(computer.signKey, 'base64url')).toString('base64url') !== computer.id) {
    throw new Error('This pairing code is damaged. Show a new one on the computer.')
  }
  if (computer.urls.length === 0) throw new Error('This pairing code carries no address a desktop app can dial.')
  const deviceKey = await device()
  let failure: ChannelError | null = null
  // One address at a time: each attempt that reaches the host asks its user, so racing would ask several times.
  for (const address of computer.urls) {
    const { setup } = channelFor(computer, deviceKey, { pairing: true, address })
    const channel = new RelayChannel(setup)
    try {
      await channel.call('pair', { code, name: app.getName(), platform: platform() }, 150_000)
      const saved: SavedRemote = { ...computer, device: deviceKey.pub.toString('base64url') }
      writeRemotes([...readRemotes().filter((c) => c.id !== saved.id), saved])
      broadcast()
      return publicRemote(saved)
    } catch (error) {
      failure = error as ChannelError
    } finally {
      channel.close()
    }
  }
  throw new Error(failure?.message ?? "The computer didn't accept the pairing.")
}

export function registerRemoteComputers() {
  ipcMain.handle('remote:list', () => readRemotes().map(publicRemote))

  ipcMain.handle('remote:add', async (_e, link: string) => {
    try {
      return await addRemote(link)
    } catch (error) {
      throw new Error(error instanceof Error ? error.message : String(error))
    }
  })

  ipcMain.handle('remote:remove', (_e, computerId: string) => {
    channels.get(computerId)?.close()
    channels.delete(computerId)
    writeRemotes(readRemotes().filter((c) => c.id !== computerId))
    broadcast()
    return true
  })

  ipcMain.handle('remote:call', async (_e, computerId: string, method: string, body: unknown, timeoutMs: number) => {
    try {
      return { ok: true, value: await (await remoteChannel(computerId)).call(method, body, timeoutMs) }
    } catch (error) {
      const e = error as Partial<ChannelError>
      return { ok: false, error: typeof e?.status === 'number' ? e : unreachable() }
    }
  })
  ipcMain.on('remote:stream:open', (e, id: string, computerId: string, path: string) => openStream(e.sender, id, computerId, path))
  ipcMain.on('remote:stream:close', (e, id: string) => {
    const key = `${e.sender.id}:${id}`
    const stop = streams.get(key)
    streams.delete(key)
    stop?.()
  })
  onAttention((on) => {
    for (const channel of channels.values()) channel.setAttended(on)
  })
  app.on('will-quit', () => closeAll())
}

/** Whether a `codync://` URL is a pairing link, so `main/auth.ts` routes it here instead of to connector OAuth. */
export const isPairingUrl = (url: string) => isPairLink(url)

/** The saved computers' file, for tests. */
export const remoteComputersFile = computersFile

/** Whether a computer was paired from a link (not SSH, and not the account's). */
export const isRemoteComputer = (id: string) => existsSync(computersFile()) && readRemotes().some((c) => c.id === id)

/** A short, stable fingerprint of this app's device key, for the settings row. */
export const deviceFingerprint = (pub: Buffer) => createHash('sha256').update(pub).digest().subarray(0, 8).toString('hex')
