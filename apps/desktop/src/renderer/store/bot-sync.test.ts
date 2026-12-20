import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import ts from 'typescript'
import { existsSync, readFileSync } from 'node:fs'
import { registerHooks } from 'node:module'
import { test, type TestContext } from 'node:test'
import type { HostAlert } from '@shared/alerts'
import type { AnalyticsEvent } from '@shared/analytics'
import type { ArtifactChunk } from '@shared/artifacts'
import type { IslandSummary } from '@shared/island'
import type { HostEvent, HostTransport } from '../client/host-client'
import type { Bot, Entry, SharedFile } from '@shared/models'
import type { RecallAnswer } from '@shared/recall'
import type { DraftFileShelf } from './draft-files'
import type { OutgoingFile } from './outgoing-files'
import { waitingTasks } from '../../shared/test-support/waiting-tasks.ts'

registerHooks({ resolve(specifier, context, nextResolve) {
  if (specifier.startsWith('@shared/')) return nextResolve(new URL(`../../shared/${specifier.slice(8)}.ts`, import.meta.url).href, context)
  if (specifier === 'electron' && context.parentURL?.includes('/main/')) return nextResolve('data:text/javascript,export const app = {}, ipcMain = {}', context)
  if (specifier === './environment' && context.parentURL?.includes('/main/')) {
    return nextResolve("data:text/javascript,export const identity = { environment: 'main', port: 19222, dataFolder: '.codync' }", context)
  }
  if (specifier.startsWith('.') && context.parentURL && !/\.[a-z]+$/.test(specifier)) {
    const url = new URL(`${specifier}.ts`, context.parentURL)
    if (existsSync(url)) return nextResolve(url.href, context)
  }
  return nextResolve(specifier, context)
}, load(url, context, nextLoad) {
  if (url.endsWith('.ts')) return { format: 'module', shortCircuit: true, source: ts.transpileModule(readFileSync(new URL(url), 'utf8'), { compilerOptions: { target: ts.ScriptTarget.ESNext, module: ts.ModuleKind.ESNext } }).outputText }
  return nextLoad(url, context)
} })

// The window's storage, empty: no cached mirror to load.
const storage = new Map<string, string>()
Object.assign(globalThis, {
  window: { addEventListener: () => {} },
  localStorage: { getItem: (k: string) => storage.get(k) ?? null, setItem: (k: string, v: string) => void storage.set(k, v), removeItem: (k: string) => void storage.delete(k) },
})

const { MIN_HOST } = await import('@shared/compat')
const { BotSync } = await import('./bot-sync.ts')
const { BotStore } = await import('./bot-store.ts')
const { DraftFiles } = await import('./draft-files.ts')
const { analytics } = await import('./analytics.ts')
const { HostClient, HostError, parseEvent } = await import('../client/host-client.ts')
const { draftOf, normalizeBot } = await import('@shared/models')
const { prefs } = await import('../lib/prefs.ts')

/** A store whose host is never reached, and the alerts it passes on. */
function storeWithAlerts() {
  const transport: HostTransport = { call: () => new Promise(() => {}), stream: () => () => {} }
  const store = new BotSync({ id: 'c1', name: 'Mac', signKey: '', urls: [] }, true, () => transport, '2.51.0')
  const passed: HostAlert[] = []
  store.onAlert = (alert) => passed.push(alert)
  // `apply` is the events stream's handler.
  const receive = (event: HostEvent) => (store as unknown as { apply(e: HostEvent, knownRevAtSubscribe: number): void }).apply(event, 0)
  return { store, passed, receive }
}

// These single-reply fixtures also distinguish the older host's transcript fallback.
function lastCompletion(store: InstanceType<typeof BotSync>, bot: Bot) {
  const ids = store.completionIdsFor(bot)
  return ids && (ids.at(-1) ?? null)
}

const alert = (botId: string): HostAlert => ({ botId, kind: 'done', title: botId, body: 'Finished.' })

const nextTurn = () => new Promise<void>((resolve) => setImmediate(resolve))
const hostHello = { version: MIN_HOST, name: 'Mac', backends: [] }
const steppedStreams = new WeakSet<TestContext>()

function storeWithStream(t: TestContext, call: HostTransport['call'] = async () => hostHello, computerId = 'stream', appVersion = MIN_HOST) {
  // Recovery fixtures step one event at a time; the streaming tests below use the real batch scheduler.
  if (!steppedStreams.has(t)) {
    steppedStreams.add(t)
    t.mock.method(globalThis, 'MessageChannel', class extends MessageChannel {
      constructor() {
        super()
        this.port2.postMessage = () => this.port1.onmessage?.(new MessageEvent('message'))
      }
    })
  }
  let onData!: (line: string) => void
  let onEnd!: Parameters<HostTransport['stream']>[2]
  let opened: ((send: (event: object) => void) => void) | undefined
  const requests: number[] = []
  const closed: number[] = []
  const transport: HostTransport = {
    call,
    stream: (path, receive, end) => {
      const request = requests.length
      requests.push(Number(new URL(path, 'http://localhost').searchParams.get('since')))
      onData = receive
      onEnd = end
      opened?.((event) => receive(JSON.stringify(event)))
      opened = undefined
      return () => { closed.push(request) }
    },
  }
  const store = new BotStore({ id: computerId, name: 'Mac', signKey: '', urls: [] }, false, () => transport, appVersion)
  t.after(() => store.retire())
  const send = (event: object) => onData(JSON.stringify(event))
  const nextStream = () => new Promise<(event: object) => void>((resolve) => { opened = resolve })
  const connect = async (rev: number, catchUp?: number, hostId = 'host', authenticatedComputerId?: string) => {
    const ready = nextStream()
    store.restartStream()
    const receive = await ready
    receive({ type: 'hello', hostId, rev, catchUp, computerId: authenticatedComputerId })
    return receive
  }
  const update = (id: string, rev: number, status: Bot['status'], completionReplyId?: string | null) => {
    send({ type: 'bot', rev, bot: { id, rev, status, completionReplyId } })
    return lastCompletion(store, store.bots.get(id)!)
  }
  const drop = (error: Parameters<typeof onEnd>[0] = null) => onEnd(error)
  return { store, send, connect, update, requests, closed, nextStream, drop }
}

const restoredEntry = (id: string, rev: number, text: string, clientNonce?: string): Entry => ({
  id, botId: 'a', seq: 1, rev, turn: 1, kind: clientNonce ? 'user' : 'agent',
  data: { text, clientNonce }, createdAt: 1, updatedAt: rev,
})

const reportText = 'Send this report'
const reportNonce = 'report-nonce'
const reportFile = { id: 'local-report', name: 'report.txt', data: Uint8Array.of(0, 65, 255) }
const reportAttachment = { id: reportFile.id, name: reportFile.name, size: reportFile.data.length }
const reportDetails = ({ id, data: { text, clientNonce, attachments } }: Entry) => ({ id, text, clientNonce, attachments })
const writableThread = (thread: string | null, rev: number) => ({
  type: 'bot', bot: { id: 'a', rev, status: 'working', work: thread ? [{ id: 'task', status: 'working', thread, talk: true, talkFiles: true }] : [] },
})

interface DeferredCall<T> {
  body: Record<string, unknown>
  reply: (answer: T) => void
  reject: (error: Error) => void
}

function storeWithDeferredSend(t: TestContext, initialRev = 130, counted = true) {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  let schema: number | undefined
  const uploads: Record<string, unknown>[] = []
  const sends: DeferredCall<{ entry: Entry }>[] = []
  const historyCalls: DeferredCall<{ entries: Entry[] }>[] = []
  const stream = storeWithStream(t, async (method, body) => {
    const params = body as Record<string, unknown>
    if (method === 'upload') uploads.push(params)
    if (method === 'send') return new Promise<{ entry: Entry }>((reply, reject) => sends.push({ body: params, reply, reject }))
    if (method === 'history') return new Promise<{ entries: Entry[] }>((reply, reject) => historyCalls.push({ body: params, reply, reject }))
    if (method === 'react') throw new HostError(404, 'No such entry')
    return { ...hostHello, schema }
  })
  const { store, connect, update, drop, requests, nextStream } = stream
  const promptsBefore = prefs.promptsSent.get()
  const daysBefore = prefs.activeDays.get()
  t.after(() => {
    prefs.promptsSent.set(promptsBefore)
    prefs.activeDays.set(daysBefore)
  })

  const startSend = async (seq = 1) => {
    await connect(initialRev, counted ? 1 : undefined)
    update('a', 128, 'idle')
    store.send(reportText, 'a', { nonce: reportNonce, files: [reportFile] })
    await nextTurn()

    const [local] = store.allEntries('a')
    assert.ok(local)
    assert.equal(local.id, `local-${reportNonce}`)
    assert.deepEqual(local.data, { text: reportText, status: 'sending', clientNonce: reportNonce, attachments: [reportAttachment] })
    assert.equal(uploads.length, 1)
    assert.equal(sends.length, 1)
    const uploadId = uploads[0]?.uploadId
    assert.ok(typeof uploadId === 'string' && uploadId)
    assert.deepEqual(uploads[0], { botId: 'a', uploadId, name: reportFile.name, data: 'AEH/', offset: 0, done: true })
    assert.deepEqual(sends[0]?.body, { botId: 'a', text: reportText, clientNonce: reportNonce, attachments: [uploadId] })
    const entry = { ...restoredEntry('sent-report', 129, reportText, reportNonce), seq }
    entry.data.attachments = [{ ...reportAttachment, id: uploadId }]
    return { local, entry, reply: sends[0]!.reply }
  }

  const disconnect = async () => {
    drop(new HostError(0, 'Events stream disconnected'))
    await nextTurn()
    assert.equal(store.shownConnection.kind, 'online')
    assert.deepEqual(requests, [0])
  }

  const reopen = async () => {
    const opened = nextStream()
    t.mock.timers.tick(1000)
    await opened
    assert.deepEqual(requests, [0, 128])
    assert.equal(store.replayedThrough, initialRev)
    assert.equal(store.shownConnection.kind, 'online')
  }

  const setSchema = (next: number) => { schema = next }
  return { ...stream, uploads, sends, historyCalls, startSend, disconnect, reopen, setSchema, confirmedCount: () => prefs.promptsSent.get() - promptsBefore }
}

type DeferredSendStore = ReturnType<typeof storeWithDeferredSend>

function lookupReport({ historyCalls }: DeferredSendStore, entry: Entry) {
  assert.deepEqual(historyCalls.map(({ body }) => body), [
    { botId: entry.botId, beforeSeq: entry.seq + 1, limit: 1 },
  ], 'the caught-up stream looks for the exact message with one bounded history request')
  return historyCalls[0]!
}

async function assertReportRetryable({ store, uploads, sends, confirmedCount }: DeferredSendStore, local: Entry) {
  assert.equal(uploads.length, 1, 'catch-up never uploads again on its own')
  assert.equal(sends.length, 1, 'catch-up never sends again on its own')
  const rows = store.allEntries('a')
  const confirmed = confirmedCount()
  store.retry(rows.find((row) => row.id === local.id) ?? local)
  await nextTurn()

  assert.deepEqual({
    rows: rows.map(({ id, data }) => ({ id, data })),
    confirmed,
    retryUploads: uploads.slice(1).map(({ name, data }) => ({ name, data })),
    retryNonces: sends.slice(1).map(({ body }) => body.clientNonce),
  }, {
    rows: [{ id: local.id, data: { ...local.data, status: 'failed' } }],
    confirmed: 0,
    retryUploads: [{ name: reportFile.name, data: 'AEH/' }],
    retryNonces: [reportNonce],
  }, 'the report stays local and a manual retry can still upload its original bytes')
  assert.deepEqual(sends[1]?.body, { ...sends[0]!.body, attachments: [uploads[1]?.uploadId] })
}

async function storeAfterReusedSendRevision(t: TestContext, seq = 2) {
  const fixture = storeWithDeferredSend(t, 128)
  const { store, disconnect, reopen, send, update, historyCalls, confirmedCount } = fixture
  const { local, entry, reply } = await fixture.startSend(seq)
  await disconnect()
  reply({ entry })
  await nextTurn()
  await reopen()

  send({ type: 'hello', hostId: 'host', rev: entry.rev, catchUp: 1 })
  assert.deepEqual(store.allEntries('a'), [local])
  assert.equal(confirmedCount(), 0)
  assert.equal(historyCalls.length, 0, 'history waits for the current stream to catch up')
  update('unrelated', entry.rev, 'idle')
  await nextTurn()

  return {
    ...fixture, local, entry,
    reportLookup: () => lookupReport(fixture, entry),
    assertRetryable: () => assertReportRetryable(fixture, local),
  }
}

async function storeDuringSendReplay(t: TestContext, counted: boolean) {
  const fixture = storeWithDeferredSend(t)
  const { disconnect, reopen, send, drop, nextStream, requests } = fixture
  const { local, entry, reply } = await fixture.startSend(2)
  await disconnect()
  await reopen()
  send({ type: 'hello', hostId: 'host', rev: 130, catchUp: counted ? 3 : undefined })
  send({ type: 'icons' })
  send({ type: 'entry', entry })

  const reconnect = async () => {
    const opened = nextStream()
    drop()
    await nextTurn()
    t.mock.timers.tick(1000)
    await opened
    assert.deepEqual(requests, [0, 128, entry.rev], 'the interrupted replay already advanced past the entry')
  }

  return { ...fixture, local, entry, reply, reconnect }
}

async function storeWithOlderReport(t: TestContext) {
  const fixture = storeWithDeferredSend(t)
  const { store, send, historyCalls, sends } = fixture
  const { local, entry } = await fixture.startSend(2)
  const earlier = restoredEntry('earlier', 64, 'Earlier message')
  const recent = { ...earlier, id: 'recent', seq: 202, rev: 130, updatedAt: 130, data: { text: 'Newer message' } }
  send({ type: 'entry', entry: recent })
  assert.equal(store.canLoadOlder('a'), true)

  const loadPage = () => {
    const before = historyCalls.length
    const loaded = store.loadOlder('a')
    assert.equal(historyCalls.length, before + 1)
    const read = historyCalls[before]!
    assert.deepEqual(read.body, { botId: 'a', beforeSeq: recent.seq, limit: 100 })
    return { loaded, read }
  }

  const failSend = async (index = 0) => {
    sends[index]!.reject(new HostError(502, 'Send reply lost'))
    await nextTurn()
    const failed = store.allEntries('a').find(({ id }) => id === local.id)
    assert.equal(failed?.data.status, 'failed')
    return failed!
  }

  return { ...fixture, entry, recent, earlier, loadPage, failSend }
}

const chatRow = (seq: number): Entry => ({
  id: `row-${seq}`, botId: 'a', seq, rev: seq + 127, turn: seq, kind: 'agent',
  data: { text: `Message ${seq}` }, createdAt: 1, updatedAt: 1,
})

const taskCard = (seq: number, task = 'task-needs-you'): Entry => ({
  ...chatRow(seq), kind: 'permission', data: { task, status: 'pending' },
})

async function storeWithRecentWindow(t: TestContext, counted = true) {
  const fixture = storeWithDeferredSend(t, 130, counted)
  const { store, connect, send, setSchema, requests, historyCalls } = fixture
  const { local, entry, reply } = await fixture.startSend(2)
  const recent = Array.from({ length: 200 }, (_, i) => chatRow(i + 53))
  const older = Array.from({ length: 52 }, (_, i) => i === 1 ? entry : chatRow(i + 1))
  const refetch = async () => {
    setSchema(2)
    await connect(379, counted ? recent.length + 1 : undefined)
    assert.equal(requests.at(-1), 0)
    send({ type: 'icons' })
    for (const entry of recent) send({ type: 'entry', entry })
    assert.equal(store.allEntries('a')[0]?.seq, 53)
  }
  const loadPage = () => {
    const index = historyCalls.length
    const loaded = store.loadOlder('a')
    assert.equal(historyCalls.length, index + 1)
    const read = historyCalls[index]!
    assert.deepEqual(read.body, { botId: 'a', beforeSeq: 53, limit: 100 })
    return { loaded, read }
  }
  return { ...fixture, local, entry, reply, recent, older, refetch, loadPage }
}

async function storeDuringHistoryReplay(t: TestContext) {
  const fixture = await storeWithRecentWindow(t)
  const { store, sends, refetch, connect, send, requests } = fixture
  sends[0]!.reject(new HostError(502, 'Send reply lost'))
  await nextTurn()
  assert.equal(store.allEntries('a').at(-1)?.data.status, 'failed')
  await refetch()
  await connect(380, 2)
  assert.equal(requests.at(-1), 379)
  send({ type: 'icons' })
  const tail = chatRow(253)
  const finishReplay = () => send({ type: 'entry', entry: tail })
  return { ...fixture, tail, finishReplay }
}

async function storeDuringLegacyHistoryReplay(t: TestContext, receipt: 'lost' | 'late' | 'pending' = 'lost') {
  const fixture = await storeWithRecentWindow(t, false)
  const { store, entry, reply, disconnect, refetch, connect, send, sends, requests } = fixture
  if (receipt === 'lost') sends[0]!.reject(new HostError(502, 'Send reply lost'))
  if (receipt === 'late') {
    await disconnect()
    reply({ entry })
  }
  await nextTurn()
  await refetch()
  const replay = await connect(380)
  assert.equal(requests.at(-1), 379)
  const finishReplay = () => {
    send({ type: 'entry', entry: chatRow(253) })
    send({ type: 'entry', entry: chatRow(254) })
  }
  const reports = () => store.allEntries('a').filter(({ data }) => data.clientNonce === reportNonce)
  return { ...fixture, reports, replay, finishReplay }
}

test("an alert passes on unless that bot's chat is on screen in a focused window", () => {
  const { store, passed, receive } = storeWithAlerts()
  store.setReading('view', 'open', true)
  receive({ type: 'alert', alert: alert('open') })
  receive({ type: 'alert', alert: alert('other') })
  assert.deepEqual(passed.map((a) => a.botId), ['other'])

  store.setReading('view', 'open', false)
  receive({ type: 'alert', alert: alert('open') })
  assert.deepEqual(passed.map((a) => a.botId), ['other', 'open'])
})

test('only a changed completion received live can reach the island', () => {
  const { store, receive } = storeWithAlerts()
  const connect = (rev: number) => receive({
    type: 'hello', hostId: 'host', rev, usage: { providers: [] }, screen: null, network: null, agentSetups: null, catchUp: 1,
  })
  const update = (rev: number, completionReplyId?: string | null) => {
    const bot = normalizeBot({ id: 'a', rev, completionReplyId })
    receive({ type: 'bot', bot })
    return lastCompletion(store, bot)
  }

  connect(10)
  assert.equal(update(9, 'before-connect'), null)
  assert.equal(update(11, 'before-connect'), null, 'new metadata for a replayed completion stays quiet')
  assert.equal(update(12, null), null)
  assert.equal(update(13, 'live'), 'live')
  assert.equal(update(14, 'live'), 'live', 'metadata before the next summary keeps the live completion')
  assert.equal(update(15, null), 'live', 'a summary during the next turn can still deliver the live completion')
  store.consumeCompletion('a', 'older')
  assert.equal(update(16, null), 'live', 'consuming an older id keeps the pending reply')
  store.consumeCompletion('a', 'live')
  assert.equal(update(17, null), null)
  assert.equal(update(18, 'before-delete'), 'before-delete')
  receive({ type: 'botDeleted', id: 'a', rev: 19 })
  assert.equal(update(18, 'before-delete'), null, 'a late update cannot restore a deleted bot or its reply')
  assert.equal(store.bots.has('a'), false)
  assert.equal(update(20, null), null, 'deletion clears the pending reply')
  assert.equal(update(21, 'before-reconnect'), 'before-reconnect')

  connect(25)
  assert.equal(update(25, 'while-offline'), 'before-reconnect', 'only the prior live completion stays pending')
  store.consumeCompletion('a', 'before-reconnect')
  assert.equal(update(26, 'while-offline'), null)
  assert.equal(update(27), undefined, 'an older host still uses the transcript fallback for live updates')
  store.retire()
})

test('a live completion can precede the hello revision after the counted catch-up', async (t) => {
  const { store, send, connect, update } = storeWithStream(t)
  await connect(120, 3)
  send({ type: 'icons' })
  assert.equal(update('a', 117, 'working', null), null)
  send({ type: 'futureEvent' })
  assert.equal(update('a', 119, 'idle', 'during-connect'), 'during-connect')
  store.consumeCompletion('a', 'during-connect')
  assert.equal(update('a', 119, 'idle', 'during-connect'), null)
  assert.equal(update('a', 122, 'working', null), null)
  assert.equal(update('a', 124, 'idle', 'next-reply'), 'next-reply')
})

test('a new subscription cannot confirm a completion from the abandoned catch-up', async (t) => {
  const { send, connect, update } = storeWithStream(t)
  await connect(100, 2)
  send({ type: 'icons' })
  update('a', 100, 'working', null)

  await connect(120, 3)
  send({ type: 'icons' })
  assert.equal(update('a', 119, 'idle', 'during-connect'), null)
  await connect(120, 1)
  send({ type: 'icons' })
  assert.equal(update('a', 119, 'idle', 'during-connect'), null)
  assert.equal(update('a', 121, 'idle', 'during-connect'), null)
  assert.equal(update('a', 123, 'idle', 'next-reply'), 'next-reply')
})

test('hiding a bot drops pending and unseen completions', async (t) => {
  const { store, send, connect } = storeWithStream(t)
  const update = (rev: number, completionReplyId: string | null, hidden = false) => {
    send({ type: 'bot', rev, bot: { id: 'a', name: 'A', rev, status: 'idle', completionReplyId, hidden } })
    return lastCompletion(store, store.bots.get('a')!)
  }
  await connect(10, 1)
  assert.equal(update(10, null), null)
  assert.equal(update(11, 'before-hide'), 'before-hide')
  assert.equal(update(12, 'before-hide', true), null)
  assert.equal(update(13, 'before-hide'), null, 'showing the bot does not restore the pending completion')
  assert.equal(update(14, null, true), null)
  assert.equal(update(15, 'while-hidden', true), null)
  assert.equal(update(16, 'while-hidden'), null, 'showing the bot does not announce a hidden completion')
  assert.equal(update(17, 'after-show'), 'after-show')

  store.setHidden(store.bots.get('a')!, true)
  store.setHidden(store.bots.get('a')!, false)
  assert.equal(update(18, 'after-show'), null, 'a local hide drops the queued reply before the host answers')
  assert.equal(update(19, 'after-local-show'), 'after-local-show')
})

test('a settings response cannot consume a later live completion event', async (t) => {
  const { store, send, connect, update } = storeWithStream(t, async (method) => {
    if (method === 'updateBot') return { bot: { id: 'a', name: 'Renamed', rev: 13, status: 'idle', completionReplyId: 'during-save' } }
    return hostHello
  })
  await connect(10, 1)
  update('a', 10, 'working', null)
  const saved = await store.save(draftOf(store.bots.get('a')!))
  assert.equal(lastCompletion(store, saved), null, 'a response alone does not show a live notice')
  send({ type: 'bot', rev: 12, bot: { id: 'a', name: 'Original', rev: 12, status: 'idle', completionReplyId: 'during-save' } })
  assert.equal(store.bots.get('a')?.name, 'Renamed')
  assert.equal(lastCompletion(store, store.bots.get('a')!), 'during-save')
  store.consumeCompletion('a', 'during-save')
  assert.equal(update('a', 13, 'idle', 'during-save'), null)
  assert.equal(update('a', 14, 'idle', 'during-save'), null)
  assert.equal(update('a', 15, 'idle', 'another-reply'), 'another-reply')
})

test('a bot save answered after subscribing keeps chat and pending sends on a normal reconnect', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  let answerSave!: (answer: unknown) => void
  let hostRev = 100
  const { store, connect, update, send, drop, nextStream, requests, closed } = storeWithStream(t, async (method) => {
    if (method === 'updateBot') return new Promise((resolve) => { answerSave = resolve })
    if (method === 'getBot') throw new HostError(404, 'unknown method')
    if (method === 'send') return new Promise(() => {})
    return { ...hostHello, hostId: 'host', rev: hostRev }
  })
  await connect(100, 2)
  update('a', 99, 'idle')
  send({ type: 'entry', entry: restoredEntry('history', 100, 'Earlier message') })
  store.send('Pending message', 'a', { nonce: 'pending' })
  const saving = store.save({ ...draftOf(store.bots.get('a')!), name: 'Renamed' })
  await nextTurn()

  drop()
  await nextTurn()
  const opened = nextStream()
  t.mock.timers.tick(1000)
  const resumed = await opened
  hostRev = 101
  const checking = nextStream()
  answerSave({ bot: { id: 'a', name: 'Renamed', rev: hostRev } })
  const snapshot = await checking
  snapshot({ type: 'hello', hostId: 'host', rev: hostRev })
  snapshot({ type: 'bot', bot: { id: 'a', name: 'Renamed', rev: hostRev } })
  assert.equal((await saving).rev, 101)
  resumed({ type: 'hello', hostId: 'host', rev: 100, catchUp: 0 })
  await nextTurn()

  assert.deepEqual({
    subscriptions: requests,
    name: store.bots.get('a')?.name,
    entries: store.allEntries('a').map(({ id, data }) => [id, data.status]),
  }, {
    subscriptions: [0, 100, 0],
    name: 'Renamed',
    entries: [['history', undefined], ['local-pending', 'sending']],
  })
  assert.ok(closed.includes(2))
  assert.ok(!closed.includes(1))
})

test('a late edit reads only the restored bot and accepts its next update', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  t.after(() => storage.clear())
  let answerSave!: (answer: unknown) => void
  let hostRev = 100
  const reads: unknown[] = []
  const { store, connect, send, requests } = storeWithStream(t, async (method, body) => {
    if (method === 'updateBot') return new Promise((resolve) => { answerSave = resolve })
    if (method === 'getBot') {
      reads.push(body)
      return { hostId: 'host', bot: { id: 'a', name: 'Restored settings', rev: 110 } }
    }
    return { ...hostHello, hostId: 'host', rev: hostRev }
  })
  await connect(100, 1)
  send({ type: 'bot', rev: 99, bot: { id: 'a', name: 'In the backup', rev: 99 } })
  const saving = store.save({ ...draftOf(store.bots.get('a')!), name: 'Lost edit' })
    .then((bot) => bot.name, (error: Error) => error.message)
  await nextTurn()

  hostRev = 140
  const resumed = await connect(hostRev, 0)
  answerSave({ bot: { id: 'a', name: 'Lost edit', rev: 130 } })
  await nextTurn()
  assert.deepEqual({ subscriptions: requests, reads }, { subscriptions: [0, 99], reads: [{ botId: 'a' }] })
  const outcome = await saving
  const restoredName = store.bots.get('a')?.name
  resumed({ type: 'bot', rev: 111, bot: { id: 'a', name: 'New edit', rev: 111 } })

  assert.deepEqual({ outcome, restoredName, nextName: store.bots.get('a')?.name }, {
    outcome: 'Try again', restoredName: 'Restored settings', nextName: 'New edit',
  })
})

for (const change of ['update', 'deletion', 'reconnect'] as const) {
  test(`confirming a late edit preserves an intervening ${change}`, async (t) => {
    let answerSave!: (answer: unknown) => void
    let answerRead!: (answer: unknown) => void
    const { store, connect, update } = storeWithStream(t, async (method) => {
      if (method === 'updateBot') return new Promise((resolve) => { answerSave = resolve })
      if (method === 'getBot') return new Promise((resolve) => { answerRead = resolve })
      return hostHello
    })
    await connect(100, 1)
    update('a', 100, 'idle')
    const saving = store.save({ ...draftOf(store.bots.get('a')!), name: 'Renamed' })
      .then((bot) => bot.name, (error: Error) => error.message)
    await nextTurn()

    const resumed = await connect(130, 0)
    const saved = { id: 'a', name: 'Renamed', rev: 130 }
    answerSave({ bot: saved })
    await nextTurn()
    const live = change === 'reconnect' ? await connect(131, 0) : resumed
    live({ type: 'bot', rev: 131, bot: { id: 'a', name: 'Latest', rev: 131, deleted: change === 'deletion' } })
    answerRead({ hostId: 'host', bot: saved })

    assert.equal(await saving, change === 'update' ? 'Latest' : 'Try again')
    assert.equal(store.bots.get('a')?.name, change === 'deletion' ? undefined : 'Latest')
  })
}

test('a late edit stops reading an old host with no matching bot', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  t.after(() => storage.clear())
  let answerSave!: (answer: unknown) => void
  const { store, connect, update, nextStream, closed } = storeWithStream(t, async (method) => {
    if (method === 'updateBot') return new Promise((resolve) => { answerSave = resolve })
    if (method === 'getBot') throw new HostError(404, 'unknown method')
    return hostHello
  })
  await connect(100, 1)
  update('a', 100, 'idle')
  const saving = store.save({ ...draftOf(store.bots.get('a')!), name: 'Lost edit' })
  const rejected = assert.rejects(saving, { message: 'Try again' })
  await nextTurn()

  await connect(140, 0)
  const checking = nextStream()
  answerSave({ bot: { id: 'a', name: 'Lost edit', rev: 130 } })
  const snapshot = await checking
  snapshot({ type: 'hello', hostId: 'host', rev: 140 })
  snapshot({ type: 'bot', bot: { id: 'b', name: 'Another bot', rev: 131 } })
  t.mock.timers.tick(10_000)
  await rejected

  assert.deepEqual([...store.bots.keys()], ['a'])
  assert.equal(store.bots.get('a')?.rev, 100)
  assert.ok(closed.includes(2))
})

for (const host of ['restored', 'restored then active', 'healthy'] as const) {
  test(`a late create reply on a ${host} host agrees with its roster`, async (t) => {
    t.mock.timers.enable({ apis: ['setTimeout'] })
    let hostRev = 100
    let answerCreate!: (answer: unknown) => void
    let sends = 0
    const { store, connect, update, send, drop, nextStream, requests } = storeWithStream(t, async (method, body) => {
      if (method === 'createBot') return new Promise((resolve) => { answerCreate = resolve })
      if (method === 'send') { sends++; return new Promise(() => {}) }
      if (method === 'library') {
        assert.deepEqual(body, { botId: 'later' })
        if (host !== 'healthy') throw new HostError(400, 'unknown bot')
        return { items: [] }
      }
      return { ...hostHello, hostId: 'host', rev: hostRev }
    })
    const history = { type: 'entry', entry: restoredEntry('history', 100, 'Earlier message') }
    await connect(100, 2)
    update('a', 99, 'idle')
    send(history)
    store.send('Pending message', 'a', { nonce: 'pending' })
    store.composerDrafts.set('a', 'Next draft')
    const saving = store.save({ ...draftOf(store.bots.get('a')!), id: undefined, name: 'Later' })
      .then((bot) => bot.id, (error: Error) => error.message)
    await nextTurn()
    assert.equal(sends, 1)

    drop()
    await nextTurn()
    hostRev = 120
    const opened = nextStream()
    t.mock.timers.tick(1000)
    await opened
    assert.deepEqual(requests, [0, 100])
    if (host === 'healthy') hostRev = 130
    if (host === 'restored then active') hostRev = 140
    answerCreate({ bot: { id: 'later', name: 'Later', rev: 130 } })
    await nextTurn()
    send({ type: 'hello', hostId: 'host', rev: 120, catchUp: 0 })
    await nextTurn()
    const expectedSave = { restored: 'Try again', 'restored then active': 'unknown bot', healthy: 'later' }
    assert.equal(await saving, expectedSave[host])
    assert.equal(store.bots.has('later'), host === 'healthy', 'the roster agrees with the reconnected host')
    assert.deepEqual(requests, [0, 100])
    assert.deepEqual(store.allEntries('a').map(({ id, data }) => [id, data.status]), [['history', undefined], ['local-pending', 'sending']])
    assert.equal(store.composerDrafts.get('a'), 'Next draft')
    assert.equal(sends, 1)
  })
}

test('a bot deleted while confirming a late save stays off the roster', async (t) => {
  let answerCreate!: (answer: unknown) => void
  let answerLibrary!: (answer: unknown) => void
  const { store, connect, update, send } = storeWithStream(t, async (method) => {
    if (method === 'createBot') return new Promise((resolve) => { answerCreate = resolve })
    if (method === 'library') return new Promise((resolve) => { answerLibrary = resolve })
    return { ...hostHello, hostId: 'host', rev: 131 }
  })
  await connect(130, 1)
  update('a', 130, 'idle')
  const saving = store.save({ ...draftOf(store.bots.get('a')!), id: undefined, name: 'Later' })
    .then((bot) => bot.id, (error: Error) => error.message)
  await nextTurn()

  await connect(131, 0)
  answerCreate({ bot: { id: 'later', name: 'Later', rev: 131 } })
  await nextTurn()
  assert.ok(answerLibrary)
  send({ type: 'bot', rev: 132, bot: { id: 'later', rev: 132, deleted: true } })
  answerLibrary({ items: [] })

  assert.deepEqual({ outcome: await saving, visible: store.bots.has('later') }, { outcome: 'Try again', visible: false })
})

test('a restore drops a bot saved ahead of the desktop event cursor', async (t) => {
  const { store, connect, update, send, requests } = storeWithStream(t, async (method) =>
    method === 'createBot' ? { bot: { id: 'later', name: 'Created later', rev: 130 } } : hostHello)
  await connect(100, 1)
  update('kept', 100, 'idle', null)
  await store.save({ ...draftOf(store.bots.get('kept')!), id: undefined, name: 'Created later' })
  assert.equal(store.bots.get('later')?.rev, 130)

  await connect(120, 0)
  await nextTurn()
  assert.deepEqual(requests, [0, 100, 0])
  send({ type: 'hello', hostId: 'host', rev: 120, catchUp: 1 })
  update('kept', 100, 'idle', null)
  assert.deepEqual([...store.bots.keys()], ['kept'])
})

for (const result of ['absent', 'present', 'different host', 'newer update', 'reconnect', 'legacy complete', 'legacy interrupted'] as const) {
  test(`an older deletion is reconciled with the reconnected host: ${result}`, { timeout: 5000 }, async (t) => {
    const reads: DeferredCall<unknown>[] = []
    const track = t.mock.method(analytics, 'track', () => {})
    const { store, connect, send, update, requests, nextStream, drop } = storeWithStream(t, async (method, body) => {
      if (method === 'updateBot') return { bot: { id: 'a', name: 'Discarded save', rev: 130 } }
      if (method === 'getBot') return new Promise((reply, reject) => { reads.push({ body: body as Record<string, unknown>, reply, reject }) })
      return hostHello
    })
    await connect(100, 2)
    update('a', 99, 'idle', null)
    send({ type: 'entry', entry: restoredEntry('history', 100, 'Earlier message') })
    store.selection = 'a'
    await store.save({ ...draftOf(store.bots.get('a')!), name: 'Discarded save' })

    const epoch = store.syncEpoch
    let current = await connect(140, 1)
    send({ type: 'icons' })
    // The live tail can buffer a deletion while catch-up is built, before hello reads the global rev.
    send({ type: 'bot', bot: { id: 'a', rev: 125, deleted: true } })
    await nextTurn()
    assert.equal(store.syncEpoch, epoch, 'unrelated revisions mask the rollback')
    assert.deepEqual(requests, [0, 100])
    assert.equal(store.bots.get('a')?.name, 'Discarded save', 'wait for an authoritative answer')

    if (result === 'newer update') update('a', 128, 'idle', null)
    if (result === 'reconnect') current = await connect(145, 0)
    if (result === 'legacy complete' || result === 'legacy interrupted') {
      assert.ok(reads[0])
      const opened = nextStream()
      reads[0].reject(new HostError(404, 'unknown method'))
      const snapshot = await opened
      snapshot({ type: 'hello', hostId: 'host', rev: 140, catchUp: result === 'legacy complete' ? 1 : 2 })
      snapshot({ type: 'bot', bot: { id: 'a', rev: 125, deleted: true } })
      drop()
    } else {
      reads[0]?.reply({
        hostId: result === 'different host' ? 'other' : 'host',
        bot: result === 'present' ? { id: 'a', rev: 135 } : null,
      })
    }
    await nextTurn()
    if (result === 'reconnect') {
      assert.equal(store.bots.has('a'), true, 'the abandoned stream cannot remove the bot')
      assert.deepEqual(requests, [0, 100, 125], 'the deletion is already behind the new cursor')
      assert.deepEqual(reads.map(({ body }) => body), [{ botId: 'a' }, { botId: 'a' }])
      reads[1]!.reply({ hostId: 'host', bot: null })
      await nextTurn()
    }
    const deleted = result === 'absent' || result === 'reconnect' || result === 'legacy complete'
    assert.equal(store.bots.has('a'), !deleted)
    assert.deepEqual(track.mock.calls.map((call) => call.arguments[0]),
      deleted ? [{ event: 'stale_bot_removed_after_deletion' }] : [])
    assert.equal(store.selection, deleted ? null : 'a')
    assert.equal(store.allEntries('a').length, deleted ? 0 : 1)
    assert.deepEqual(reads[0]?.body, { botId: 'a' })
    if (deleted) {
      current({ type: 'bot', bot: { id: 'a', rev: 124 } })
      assert.equal(store.bots.has('a'), false, 'a buffered older bot cannot resurrect it')
    }
  })
}

for (const result of ['absent', 'present', 'newer replay', 'replacement host'] as const) {
  test(`a cached pending deletion after desktop restart: ${result}`, { timeout: 5000 }, async (t) => {
    const computerId = `pending-deletion-${result}`
    const cacheKey = `codync-mirror-local-${computerId}`
    const draftKey = `codync-drafts-v1-${JSON.stringify(['local', computerId])}`
    t.after(() => { storage.delete(cacheKey); storage.delete(draftKey) })
    const reads: DeferredCall<unknown>[] = []
    const call: HostTransport['call'] = async (method, body) => {
      if (method === 'updateBot') return { bot: { id: 'a', name: 'Cached save', rev: 130 } }
      if (method === 'getBot') return new Promise((reply, reject) => { reads.push({ body: body as Record<string, unknown>, reply, reject }) })
      return hostHello
    }
    const first = storeWithStream(t, call, computerId)
    await first.connect(100, 2)
    first.update('a', 99, 'idle', null)
    first.send({ type: 'entry', entry: restoredEntry('history', 100, 'Earlier message') })
    const unsent = restoredEntry('local-unsent', 0, 'Retry me', 'unsent')
    first.store.entries.get('a')!.push({ ...unsent, data: { ...unsent.data, status: 'failed' } })
    await first.store.save({ ...draftOf(first.store.bots.get('a')!), name: 'Cached save' })
    first.store.composerDrafts.set('a', 'Unsent draft')
    first.store.composerDrafts.set('kept', 'Another draft')

    const deletion = { type: 'bot', bot: { id: 'a', rev: 125, deleted: true } }
    await first.connect(140, 1)
    first.update('kept', 120, 'idle', null)
    first.send(deletion)
    first.send(deletion)
    first.update('kept', 140, 'idle', null)
    assert.equal(reads.length, 1, 'the duplicate deletion shares the outstanding check')
    first.store.saveCache()
    first.store.retire()

    const reopened = storeWithStream(t, call, computerId)
    assert.equal(reopened.store.bots.get('a')?.name, 'Cached save')
    assert.equal(reopened.store.composerDrafts.get('a'), 'Unsent draft')
    reopened.store.draftFiles.set('a', [reportFile])
    reopened.store.sidePanels.set('a/thread/t', { open: true })
    await reopened.connect(145, 1, result === 'replacement host' ? 'replacement' : 'host')
    assert.deepEqual(reopened.requests, [140], 'the cursor already passed the deletion')
    if (result === 'newer replay' || result === 'replacement host') {
      reopened.send({ type: 'bot', bot: { id: 'a', name: 'Current row', rev: 143 } })
      reads[0]!.reply({ hostId: 'host', bot: null })
      await nextTurn()
      assert.equal(reads.length, 1, 'no confirmation is needed for the current row')
      assert.equal(reopened.store.bots.get('a')?.name, 'Current row')
      assert.equal(reopened.store.composerDrafts.get('a'), result === 'replacement host' ? '' : 'Unsent draft')
      assert.deepEqual(reopened.store.draftFiles.get('a'), result === 'replacement host' ? [] : [reportFile])
    } else {
      reopened.send({ type: 'icons' })
      reads[0]!.reply({ hostId: 'host', bot: null })
      await nextTurn()
      assert.equal(reopened.store.bots.get('a')?.name, 'Cached save', 'the retired store cannot resolve the new check')
      reads[1]?.reply({ hostId: 'host', bot: result === 'absent' ? null : { id: 'a', rev: 145 } })
      await nextTurn()
      assert.equal(reopened.store.bots.has('a'), result === 'present', 'the roster agrees with the authoritative answer')
      assert.equal(reopened.store.sidePanels.get('a/thread/t').open, result === 'present')
      assert.deepEqual(reads.map(({ body }) => body), [{ botId: 'a' }, { botId: 'a' }], 'reopening retries the lost confirmation')
      reopened.send(deletion)
      assert.equal(reads.length, 2, 'a resolved deletion is not checked again on the same stream')
      assert.deepEqual(reopened.store.allEntries('a').map(({ id }) => id), result === 'present' ? ['history', 'local-unsent'] : ['local-unsent'])
      assert.equal(reopened.store.bots.get('kept')?.rev, 140)
      assert.equal(reopened.store.composerDrafts.get('a'), 'Unsent draft')
      assert.equal(reopened.store.composerDrafts.get('kept'), 'Another draft')
      assert.deepEqual(reopened.store.draftFiles.get('a'), [reportFile])
      reopened.store.saveCache()
      reopened.store.retire()
      const settled = storeWithStream(t, call, computerId)
      await settled.connect(145, 0)
      assert.equal(reads.length, 2, 'the settled cache no longer needs a confirmation')
      assert.equal(settled.store.bots.has('a'), result === 'present')
    }
  })
}

test('a queued working snapshot still allows the preceding live reply to notify once', async (t) => {
  const { store, connect, update } = storeWithStream(t)
  await connect(100, 1)
  update('a', 100, 'working', null)
  await connect(120, 1)
  assert.equal(update('a', 120, 'working', null), null)
  assert.equal(update('a', 119, 'idle', 'first-reply'), 'first-reply')
  assert.equal(store.bots.get('a')?.status, 'working')
  store.consumeCompletion('a', 'first-reply')
  assert.equal(update('a', 119, 'idle', 'first-reply'), null)
  assert.equal(update('a', 122, 'idle', 'second-reply'), 'second-reply')
})

test('a restored host discards the abandoned stream and rebuilds the bot and chat mirror', async (t) => {
  const { store, send, connect, update, requests } = storeWithStream(t)
  const entry = (id: string, rev: number, text: string): Entry => ({
    id, botId: 'a', seq: id === 'saved' ? 1 : rev, rev, turn: 1, kind: 'agent', data: { final: true, text }, createdAt: rev, updatedAt: rev,
  })
  const bot = (id: string, name: string, rev: number, status: Bot['status'], completionReplyId: string | null = null) =>
    ({ type: 'bot', rev, bot: { id, name, rev, status, completionReplyId } })

  await connect(130, 4)
  send(bot('a', 'Renamed Alpha', 121, 'idle', 'abandoned-reply'))
  send({ type: 'entry', entry: entry('saved', 122, 'Edited later') })
  send({ type: 'entry', entry: entry('abandoned-reply', 126, 'Written later') })
  send(bot('later', 'Created later', 128, 'idle'))
  const local: Entry = {
    ...entry('local-unsent', 0, 'Pending send'), kind: 'user', seq: Number.MAX_SAFE_INTEGER, data: { text: 'Pending send', status: 'failed' },
  }
  store.entries.get('a')!.push(local)
  store.composerDrafts.set('a', 'Draft to keep')
  t.after(() => storage.clear())

  const abandoned = await connect(24, 1)
  abandoned(bot('extra', 'From the abandoned stream', 129, 'idle'))
  await new Promise<void>((resolve) => setImmediate(resolve))
  assert.deepEqual(requests, [0, 128, 0])

  send({ type: 'hello', hostId: 'host', rev: 24, catchUp: 4 })
  send({ type: 'icons' })
  send(bot('b', 'Beta', 19, 'idle', 'historical-reply'))
  send(bot('a', 'Alpha', 21, 'working'))
  send({ type: 'entry', entry: entry('saved', 22, 'Before the edit') })
  assert.deepEqual([...store.bots.keys()], ['b', 'a'])
  assert.equal(store.bots.get('a')?.name, 'Alpha')
  assert.equal(store.bots.get('a')?.status, 'working')
  assert.deepEqual(store.allEntries('a'), [entry('saved', 22, 'Before the edit'), local])
  assert.equal(store.composerDrafts.get('a'), 'Draft to keep')
  assert.equal(lastCompletion(store, store.bots.get('b')!), null)
  assert.equal(update('b', 22, 'idle', 'historical-reply'), null)
  assert.equal(update('a', 23, 'idle', 'fresh-reply'), 'fresh-reply')
  store.consumeCompletion('a', 'fresh-reply')
  assert.equal(update('a', 23, 'idle', 'fresh-reply'), null)
  assert.equal(update('a', 25, 'idle', 'fresh-reply'), null)

  await connect(25, 0)
  await new Promise<void>((resolve) => setImmediate(resolve))
  assert.deepEqual(requests, [0, 128, 0, 25], 'a normal reconnect keeps its cursor')
})

function artifactVersion(title: string, updatedAt: number, rev?: number, botId = 'a'): ArtifactChunk {
  const bytes = Buffer.from(`<p>${title}</p>`)
  const artifact = { botId, id: 'report', title, ...(rev == null ? {} : { rev }), updatedAt, createdAt: 10, size: bytes.length, sha256: createHash('sha256').update(bytes).digest('hex') }
  return { artifact, size: bytes.length, data: bytes.toString('base64') }
}

function artifactEntry(id: string, rev: number, { artifact }: ArtifactChunk, seq = rev): Entry {
  const { updatedAt, title } = artifact
  return { id, rev, seq, botId: artifact.botId, kind: 'agent', turn: 1, createdAt: updatedAt, updatedAt,
    data: { final: true, artifact: { id: artifact.id, title, updatedAt } } }
}

function recordArtifactOpens(t: TestContext) {
  const opened: string[] = []
  Object.defineProperty(window, 'codync', { configurable: true, value: { artifacts: {
    openInBrowser: async (_id: string, bytes: Uint8Array) => { opened.push(new TextDecoder().decode(bytes)) },
  } } })
  t.after(() => { Reflect.deleteProperty(window, 'codync') })
  return opened
}

test('artifact exports use matching HTML offline and recheck it after reconnect', { timeout: 5000 }, async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const track = t.mock.method(analytics, 'track', (_event: AnalyticsEvent) => {})
  const exportsReported = () => track.mock.calls.map(({ arguments: [event] }) => event).filter((event) => event.event === 'artifact_offline_export_used')
  const original = artifactVersion('Offline report', 20, 20)
  const updated = artifactVersion('Updated while away', 21, 21)
  const latest = artifactVersion('Published just before disconnect', 22, 22)
  let reply = original
  let reads = 0
  const opened = recordArtifactOpens(t)
  const saved: { file: SharedFile; html: string }[] = []
  let file: SharedFile
  let html = ''
  Object.assign(window.codync, { files: {
    begin: async (metadata: SharedFile) => { file = metadata; html = ''; return 'save' },
    write: async (_handle: string, _offset: number, bytes: Uint8Array) => { html += new TextDecoder().decode(bytes) },
    finish: async () => { saved.push({ file, html }) },
    cancel: async () => {},
  } })
  const { store, connect, send, drop, nextStream } = storeWithStream(t, async (method) => {
    if (method === 'readArtifact') { reads++; return reply }
    return hostHello
  })
  await connect(20, 0)
  await store.artifacts.openInBrowser(store.client, original.artifact)
  assert.deepEqual(exportsReported(), [])
  drop()
  await nextTurn()
  assert.equal(store.artifacts.connection, null)
  await store.artifacts.save(store.client, original.artifact)
  await store.artifacts.openInBrowser(store.client, original.artifact)
  assert.equal(reads, 1, 'both offline exports use the already displayed bytes')
  assert.deepEqual(saved, [{
    file: { id: original.artifact.id, name: 'Offline report.html', size: original.size, sha256: original.artifact.sha256 },
    html: '<p>Offline report</p>',
  }])
  const offlineReports = [{ event: 'artifact_offline_export_used' }, { event: 'artifact_offline_export_used' }]
  assert.deepEqual(exportsReported(), offlineReports)

  const cancelSave = t.mock.method(window.codync.files, 'begin', async () => null)
  await store.artifacts.save(store.client, original.artifact)
  cancelSave.mock.restore()
  const failSave = t.mock.method(window.codync.files, 'finish', async () => { throw new Error('Write failed') })
  await assert.rejects(store.artifacts.save(store.client, original.artifact), /Write failed/)
  failSave.mock.restore()
  const failOpen = t.mock.method(window.codync.artifacts, 'openInBrowser', async () => { throw new Error('Browser unavailable') })
  await assert.rejects(store.artifacts.openInBrowser(store.client, original.artifact), /Browser unavailable/)
  failOpen.mock.restore()
  assert.deepEqual(exportsReported(), offlineReports)

  reply = updated
  const reconnected = nextStream()
  t.mock.timers.tick(1000)
  await reconnected
  send({ type: 'hello', hostId: 'host', rev: 21, catchUp: 0 })
  await store.artifacts.openInBrowser(store.client, original.artifact)
  assert.equal(reads, 2, 'a fresh connection must confirm the version')
  assert.deepEqual(opened, ['<p>Offline report</p>', '<p>Offline report</p>', '<p>Updated while away</p>'])

  send({ type: 'artifact', artifact: latest.artifact })
  drop()
  await nextTurn()
  await assert.rejects(store.artifacts.save(store.client, latest.artifact), /Connect to this computer/)
  await assert.rejects(store.artifacts.openInBrowser(store.client, latest.artifact), /Connect to this computer/)
  assert.equal(reads, 2)
  assert.equal(saved.length, 1)
  assert.equal(opened.length, 3)
  assert.deepEqual(exportsReported(), offlineReports)
})

test('a rendered card blocks offline artifact exports while its newer HTML is still loading', { timeout: 5000 }, async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const original = artifactVersion('Cached report', 20, 20)
  const latest = artifactVersion('New report card', 22, 22)
  const opened = recordArtifactOpens(t)
  const saved: string[] = []
  const begin = t.mock.fn(async () => 'save')
  Object.assign(window.codync, { files: {
    begin,
    write: async (_handle: string, _offset: number, bytes: Uint8Array) => { saved.push(new TextDecoder().decode(bytes)) },
    finish: async () => {},
    cancel: async () => {},
  } })
  let finishRead!: (value: ArtifactChunk) => void
  let reads = 0
  const { store, connect, drop, nextStream, send } = storeWithStream(t, async (method, body) => {
    if (method !== 'readArtifact') return hostHello
    assert.deepEqual(body, { botId: 'a', artifactId: 'report', offset: 0 })
    if (++reads === 1) return original
    if (reads > 2) return latest
    return new Promise<ArtifactChunk>((resolve) => { finishRead = resolve })
  })
  await connect(20, 0)
  const loadCard = (version: ArtifactChunk) => {
    const rev = version.artifact.updatedAt
    store.artifacts.loadCard(store.client, artifactEntry(`card-${rev}`, rev, version))
  }
  loadCard(original)
  await store.artifacts.openInBrowser(store.client, original.artifact)
  loadCard(latest)
  loadCard(original)
  assert.equal(reads, 2, 'the newer card started a read that has not returned')
  assert.equal(store.artifacts.byId.get('report')?.sha256, original.artifact.sha256, 'no newer artifact event arrived')
  drop()
  await nextTurn()
  assert.equal(store.artifacts.connection, null)
  assert.equal(store.artifacts.html.get('report')?.sha256, original.artifact.sha256, 'older verified HTML is still cached')
  await Promise.all([
    assert.rejects(store.artifacts.save(store.client, original.artifact), /Connect to this computer/),
    assert.rejects(store.artifacts.openInBrowser(store.client, original.artifact), /Connect to this computer/),
  ])
  assert.equal(begin.mock.callCount(), 0)
  assert.deepEqual(opened, ['<p>Cached report</p>'])
  finishRead(latest)
  await nextTurn()
  assert.equal(store.artifacts.html.get('report')?.sha256, original.artifact.sha256, 'the disconnected read cannot fill the cache')

  const reconnecting = nextStream()
  t.mock.timers.tick(1000)
  await reconnecting
  send({ type: 'hello', hostId: 'host', rev: 22, catchUp: 0 })
  await store.artifacts.openInBrowser(store.client, original.artifact)
  drop()
  await nextTurn()
  assert.equal(store.artifacts.connection, null)
  await store.artifacts.save(store.client, latest.artifact)
  await store.artifacts.openInBrowser(store.client, latest.artifact)
  assert.equal(reads, 3, 'the matching revision is exported without a connection')
  assert.deepEqual(saved, ['<p>New report card</p>'])
  assert.deepEqual(opened, ['<p>Cached report</p>', '<p>New report card</p>', '<p>New report card</p>'])
})

for (const refresh of ['Library', 'readArtifact', 'newer card', 'distinct same-time card', 'revised same-time card'] as const) {
  test(`a restored report rechecks a card-only hint from the previous connection (${refresh})`, { timeout: 5000 }, async (t) => {
    t.mock.timers.enable({ apis: ['setTimeout'] })
    t.mock.method(analytics, 'track', () => {})
    const cached = artifactVersion('Cached report', 15, 15)
    const restored = artifactVersion('Restored report', 20, 20)
    const abandoned = artifactVersion('Abandoned card', 32, 27)
    const newer = artifactVersion('Current card', 25, 36)
    const abandonedCard = artifactEntry('abandoned', 28, abandoned)
    const newCard = refresh === 'newer card' ? artifactEntry('new', 36, newer)
      : refresh === 'distinct same-time card' ? artifactEntry('new', 36, abandoned)
      : refresh === 'revised same-time card' ? artifactEntry(abandonedCard.id, 36, abandoned, abandonedCard.seq)
      : null
    const opened = recordArtifactOpens(t)
    const begin = t.mock.fn(async (_file: SharedFile) => 'save')
    const saved: string[] = []
    Object.assign(window.codync, { files: {
      begin,
      write: async (_handle: string, _offset: number, bytes: Uint8Array) => { saved.push(new TextDecoder().decode(bytes)) },
      finish: async () => {},
      cancel: async () => {},
    } })
    let finishRead!: (html: ArtifactChunk) => void
    let reads = 0
    const { store, connect, update, send, drop, nextStream, requests } = storeWithStream(t, async (method, body) => {
      if (method === 'library') return { items: [{ kind: 'artifact', at: restored.artifact.updatedAt, artifact: restored.artifact }] }
      if (method !== 'readArtifact') return { ...hostHello, hostId: 'host' }
      assert.deepEqual(body, { botId: 'a', artifactId: 'report', offset: 0 })
      if (++reads === 1) return cached
      return new Promise<ArtifactChunk>((resolve) => { finishRead = resolve })
    })
    const loadedCard = (id: string) => {
      const card = store.allEntries('a').find((entry) => entry.id === id)
      assert.ok(card)
      return card
    }
    const loadCard = (entry: Entry) => store.artifacts.loadCard(store.client, entry)
    const open = () => store.artifacts.openInBrowser(store.client, cached.artifact)
    const save = () => store.artifacts.save(store.client, cached.artifact)
    await connect(28, 1)
    update('a', 28, 'idle')
    const epoch = store.syncEpoch
    await open()
    send({ type: 'entry', entry: abandonedCard })
    const retained = loadedCard(abandonedCard.id)
    loadCard(retained)
    assert.equal(reads, 2)
    const finishAbandoned = finishRead
    assert.equal(store.artifacts.byId.get('report')?.rev, 15, 'only the card, not its details, was seen')
    drop()
    await nextTurn()
    await assert.rejects(open(), /Connect to this computer/)
    await assert.rejects(save(), /Connect to this computer/)

    const reconnecting = nextStream()
    t.mock.timers.tick(1000)
    await reconnecting
    send({ type: 'hello', hostId: 'host', rev: 35, catchUp: 1 })
    update('a', 35, 'idle')
    assert.deepEqual(requests, [0, 28], 'unrelated writes put the restored host beyond the old cursor')
    assert.equal(store.syncEpoch, epoch, 'the restore does not reset the mirror')
    finishAbandoned(abandoned)
    await nextTurn()
    assert.equal(store.artifacts.byId.get('report')?.rev, 15, 'the old read cannot confirm its card')
    loadCard(retained)
    if (newCard) {
      send({ type: 'entry', entry: newCard })
      loadCard(loadedCard(newCard.id))
      loadCard(retained)
    }
    if (refresh !== 'readArtifact') {
      const items = await store.artifacts.library(store.client, 'a')
      assert.deepEqual(items, [{ kind: 'artifact', at: 20, artifact: restored.artifact }])
      assert.equal(store.artifacts.html.has('report'), false, 'the old hash cannot satisfy the restored row')
    }
    const exporting = newCard
      ? Promise.all([assert.rejects(open(), /Try again/), assert.rejects(save(), /Try again/)])
      : open()
    finishRead(restored)
    await exporting
    if (newCard) {
      assert.equal(store.artifacts.html.get('report')?.sha256, restored.artifact.sha256, 'even verified HTML is behind this connection’s card')
      drop()
      await nextTurn()
      await assert.rejects(open(), /Connect to this computer/)
      await assert.rejects(save(), /Connect to this computer/)
      assert.equal(begin.mock.callCount(), 0)
      assert.deepEqual(opened, ['<p>Cached report</p>'])
    } else {
      send({ type: 'entry', entry: abandonedCard })
      const reloaded = loadedCard(abandonedCard.id)
      assert.notEqual(reloaded.data.artifact, retained.data.artifact, 'history may reconstruct the same card revision')
      loadCard(reloaded)
      await save()
      assert.equal(reads, 3, 'the restored bytes can be reused after the stale card renders again')
      assert.deepEqual(begin.mock.calls.map(({ arguments: [file] }) => file), [{
        id: 'report', name: 'Restored report.html', size: restored.size, sha256: restored.artifact.sha256,
      }])
      assert.deepEqual(saved, ['<p>Restored report</p>'])
      assert.deepEqual(opened, ['<p>Cached report</p>', '<p>Restored report</p>'])
    }
  })
}

for (const scope of ['chat', 'thread'] as const) {
  test(`a retained artifact card first shown after reconnect permits confirmed restored HTML (${scope})`, { timeout: 5000 }, async (t) => {
    t.mock.timers.enable({ apis: ['setTimeout'] })
    t.mock.method(analytics, 'track', () => {})
    const lane = scope === 'thread' ? 'report-thread' : 'a'
    const abandoned = artifactVersion('Abandoned report', 32, 29, lane)
    const restored = artifactVersion('Restored report', 20, 20, lane)
    const opened = recordArtifactOpens(t)
    let reply = abandoned
    const { store, connect, send, update, drop, nextStream } = storeWithStream(t, async (method) => {
      if (method === 'readArtifact') return reply
      if (method === 'library') return { items: [{ kind: 'artifact', at: 20, artifact: restored.artifact }] }
      return hostHello
    })
    const entries = () => scope === 'thread' ? store.threadEntriesOf(lane) : store.allEntries(lane)
    await connect(30, 1)
    update('a', 30, 'idle')
    const card = artifactEntry('abandoned', 30, abandoned)
    if (scope === 'thread') {
      t.after(store.watchThread(lane))
      send({ type: 'threadEntry', thread: lane, entry: card })
    } else {
      send({ type: 'entry', entry: card })
      await store.artifacts.openInBrowser(store.client, abandoned.artifact)
    }
    const [retained] = entries()
    assert.ok(retained)
    drop()
    await nextTurn()

    reply = restored
    const reconnecting = nextStream()
    t.mock.timers.tick(1000)
    await reconnecting
    send({ type: 'hello', hostId: 'host', rev: 40, catchUp: 1 })
    update('a', 40, 'idle')
    assert.equal(entries()[0], retained)
    await store.artifacts.library(store.client, lane)
    store.artifacts.loadCard(store.client, retained)
    await store.artifacts.openInBrowser(store.client, abandoned.artifact)
    assert.deepEqual(opened, scope === 'thread' ? ['<p>Restored report</p>'] : ['<p>Abandoned report</p>', '<p>Restored report</p>'])
  })
}

test('a removed report card does not block offline export on disconnect', { timeout: 5000 }, async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  t.mock.method(analytics, 'track', () => {})
  const cached = artifactVersion('Cached report', 15, 15)
  const removed = artifactEntry('removed', 25, artifactVersion('Removed card', 25, 24))
  const opened = recordArtifactOpens(t)
  const { store, connect, send, update, drop } = storeWithStream(t, async (method) => method === 'readArtifact' ? cached : hostHello)
  await connect(28, 1)
  update('a', 28, 'idle')
  await store.artifacts.openInBrowser(store.client, cached.artifact)
  send({ type: 'entry', entry: removed })
  send({ type: 'entry', entry: { ...removed, rev: 26, data: { ...removed.data, removed: true } } })
  assert.equal(store.entries.get('a')?.find(({ id }) => id === removed.id)?.data.removed, true)
  assert.equal(store.allEntries('a').length, 0)
  drop()
  await nextTurn()
  await store.artifacts.openInBrowser(store.client, cached.artifact)
  assert.deepEqual(opened, ['<p>Cached report</p>', '<p>Cached report</p>'])
})

test('a rewind shows an older artifact title and reads its HTML again', { timeout: 5000 }, async (t) => {
  const backup = artifactVersion('Before the edit', 21)
  let current = artifactVersion('After the edit', 129)
  const opened = recordArtifactOpens(t)
  const { store, send, connect, update } = storeWithStream(t, async (method) => method === 'readArtifact' ? current : hostHello)
  t.after(() => storage.clear())
  await connect(130, 1)
  update('a', 128, 'idle')
  send({ type: 'artifact', artifact: current.artifact })
  await store.artifacts.openInBrowser(store.client, current.artifact)
  assert.deepEqual(opened, ['<p>After the edit</p>'])

  current = backup
  await connect(24, 0)
  await nextTurn()
  send({ type: 'hello', hostId: 'host', rev: 24, catchUp: 1 })
  update('a', 23, 'idle')
  send({ type: 'artifact', artifact: backup.artifact })
  await store.artifacts.openInBrowser(store.client, backup.artifact)
  assert.deepEqual({ title: store.artifacts.byId.get('report')?.title, opened }, {
    title: 'Before the edit', opened: ['<p>After the edit</p>', '<p>Before the edit</p>'],
  })
})

test('a Library read can restore an older title without rewinding the stream', { timeout: 5000 }, async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const discarded = artifactVersion('Discarded edit', 30, 30)
  const restored = artifactVersion('Restored title', 12, 12)
  const newer = artifactVersion('Current update', 10, 36)
  const legacy = artifactVersion('Legacy update', 40)
  const list = ({ artifact }: ArtifactChunk) => ({ items: [{ kind: 'artifact', at: artifact.updatedAt, artifact }] })
  const reads: ((answer: ReturnType<typeof list>) => void)[] = []
  const track = t.mock.method(analytics, 'track', (_event: AnalyticsEvent) => {})
  const opened = recordArtifactOpens(t)
  let html = discarded
  const { store, send, connect, update, requests, drop, nextStream } = storeWithStream(t, async (method) => {
    if (method === 'library') return new Promise((resolve) => reads.push(resolve))
    if (method === 'readArtifact') return html
    return { ...hostHello, hostId: 'host' }
  })
  const sendOld = await connect(28, 1)
  update('a', 28, 'idle')
  send({ type: 'artifact', artifact: discarded.artifact })
  await store.artifacts.openInBrowser(store.client, discarded.artifact)
  const epoch = store.syncEpoch
  const client = store.client
  const read = () => store.artifacts.library(store.client, 'a')
  const oldConnection = assert.rejects(read(), /Try again/)

  drop()
  await nextTurn()
  const connected = nextStream()
  t.mock.timers.tick(1000)
  await connected
  send({ type: 'hello', hostId: 'host', rev: 35, catchUp: 0 })
  assert.deepEqual(requests, [0, 28])
  assert.equal(store.syncEpoch, epoch)
  assert.equal(store.client, client, 'the automatic reconnect reuses the client')
  assert.equal(store.artifacts.byId.get('report')?.title, 'Discarded edit', 'the card stays visible pending a fresh read')
  const correction = read()
  reads[1](list(restored))
  await correction
  sendOld({ type: 'artifact', artifact: discarded.artifact })
  assert.equal(store.artifacts.byId.get('report')?.title, 'Restored title')
  assert.equal(store.artifacts.html.has('report'), false, 'the older connection’s HTML is invalidated')
  html = restored
  await store.artifacts.openInBrowser(store.client, restored.artifact)
  assert.deepEqual(opened, ['<p>Discarded edit</p>', '<p>Restored title</p>'])

  const late = read()
  send({ type: 'artifact', artifact: newer.artifact })
  reads[2](list(restored))
  assert.deepEqual(await late, list(newer).items)
  send({ type: 'artifact', artifact: discarded.artifact })
  assert.equal(store.artifacts.byId.get('report')?.title, 'Current update')
  reads[0](list(discarded))
  await oldConnection
  const legacyRead = read()
  send({ type: 'artifact', artifact: legacy.artifact })
  reads[3](list(artifactVersion('Older legacy read', 39)))
  assert.deepEqual(await legacyRead, list(legacy).items)
  assert.deepEqual(requests, [0, 28])
  assert.deepEqual(track.mock.calls.map(({ arguments: args }) => args[0]), [{ event: 'library_title_revision_regressed' }])
})

for (const kind of ['ordinary', 'legacy', 'catch-up', 'other computer', 'other host'] as const) {
  test(`Library title reporting respects the connection: ${kind}`, { timeout: 5000 }, async (t) => {
    const prior = artifactVersion('Edited title', 30, 30).artifact
    const current = kind === 'ordinary' ? prior : artifactVersion('Earlier title', 18, kind === 'legacy' ? undefined : 18).artifact
    const track = t.mock.method(analytics, 'track', (_event: AnalyticsEvent) => {})
    let hostId = 'host'
    let computerId = 'computer'
    const { store, send, connect, update } = storeWithStream(t, async (method) =>
      method === 'library' ? { items: [{ kind: 'artifact', at: current.updatedAt, artifact: current }] } : { ...hostHello, hostId, computerId })
    await connect(30, 1)
    update('a', 10, 'idle')
    send({ type: 'artifact', artifact: prior })
    if (kind === 'catch-up') send({ type: 'artifact', artifact: { ...prior, id: 'second' } })

    if (kind === 'other host') hostId = 'other'
    if (kind === 'other computer') computerId = 'other'
    await connect(35, kind === 'catch-up' ? 2 : 0, hostId)
    if (kind === 'catch-up') {
      send({ type: 'artifact', artifact: current })
      send({ type: 'artifact', artifact: { ...current, id: 'second' } })
      assert.equal(store.artifacts.byId.get('second')?.title, current.title)
    }
    await store.artifacts.library(store.client, 'a')
    await store.artifacts.library(store.client, 'a')
    assert.equal(store.artifacts.byId.get('report')?.title, current.title)
    assert.deepEqual(track.mock.calls.map(({ arguments: args }) => args[0]), kind === 'catch-up' ? [{ event: 'library_title_revision_regressed' }] : [])
  })
}

test('a library reply after subscribing survives an older hello on the same host', async (t) => {
  const { artifact } = artifactVersion('New report', 101, 101)
  const { store, connect, update, nextStream, send, requests } = storeWithStream(t, async (method) =>
    method === 'library' ? { items: [{ kind: 'artifact', at: 101, artifact }] } : hostHello)
  await connect(100, 1)
  update('a', 100, 'idle')
  const opened = nextStream()
  store.restartStream()
  await opened
  await store.artifacts.library(store.client, 'a')
  send({ type: 'hello', hostId: 'host', rev: 100, catchUp: 0 })
  await nextTurn()
  assert.deepEqual({ requests, title: store.artifacts.byId.get('report')?.title }, { requests: [0, 100], title: 'New report' })
})

test('a restore older than a directly read artifact drops its cached title and HTML', { timeout: 5000 }, async (t) => {
  t.mock.method(analytics, 'track', () => {})
  const backup = artifactVersion('Before the edit', 21, 24)
  let current = artifactVersion('After the edit', 129, 130)
  const opened = recordArtifactOpens(t)
  const { store, send, connect, update, nextStream, requests } = storeWithStream(t, async (method) => {
    if (method === 'readArtifact') return current
    if (method === 'library') return { items: [{ kind: 'artifact', at: current.artifact.updatedAt, artifact: current.artifact }] }
    return hostHello
  })
  t.after(() => storage.clear())
  await connect(23, 1)
  update('a', 23, 'idle')
  await store.artifacts.openInBrowser(store.client, current.artifact)
  assert.deepEqual(opened, ['<p>After the edit</p>'])

  current = backup
  const subscribed = nextStream()
  store.restartStream()
  await subscribed
  await store.artifacts.library(store.client, 'a')
  send({ type: 'hello', hostId: 'host', rev: 24, catchUp: 0 })
  await nextTurn()
  assert.deepEqual(requests, [0, 23, 0])
  send({ type: 'hello', hostId: 'host', rev: 24, catchUp: 2 })
  update('a', 23, 'idle')
  send({ type: 'artifact', artifact: backup.artifact })
  await store.artifacts.openInBrowser(store.client, backup.artifact)
  assert.equal(store.artifacts.byId.get('report')?.title, 'Before the edit')
  assert.deepEqual(opened, ['<p>After the edit</p>', '<p>Before the edit</p>'])
})

test('a rewind ignores old artifact reads, list results and rename replies', { timeout: 5000 }, async (t) => {
  const previous = artifactVersion('Abandoned title', 129)
  const backup = artifactVersion('Restored title', 21)
  const opened = recordArtifactOpens(t)
  const calls = new Map<string, (answer: unknown) => void>()
  const { store, send, connect, update } = storeWithStream(t, async (method) => {
    if (method === 'readArtifact' || method === 'library' || method === 'renameArtifact') {
      return new Promise((resolve) => calls.set(method, resolve))
    }
    return hostHello
  })
  t.after(() => storage.clear())
  await connect(130, 1)
  update('a', 128, 'idle')
  const pending = Promise.allSettled([
    store.artifacts.openInBrowser(store.client, previous.artifact),
    store.artifacts.library(store.client, 'a'),
    store.artifacts.rename(store.client, 'a', 'report', previous.artifact.title),
  ])
  await nextTurn()

  await connect(24, 0)
  await nextTurn()
  send({ type: 'hello', hostId: 'host', rev: 24, catchUp: 1 })
  update('a', 23, 'idle')
  send({ type: 'artifact', artifact: backup.artifact })
  calls.get('readArtifact')!(previous)
  calls.get('library')!({ items: [{ kind: 'artifact', at: 129, artifact: previous.artifact }] })
  calls.get('renameArtifact')!({ artifact: previous.artifact })
  assert.deepEqual({ outcomes: (await pending).map(({ status }) => status), title: store.artifacts.byId.get('report')?.title, opened }, {
    outcomes: ['rejected', 'rejected', 'rejected'], title: 'Restored title', opened: [],
  })
  assert.equal(store.artifacts.html.has('report'), false)
  assert.equal(store.artifacts.failed.has('report'), false)
})

test('restoring a thread drops old history and late replies but keeps the unsent files', async (t) => {
  const reads: DeferredCall<{ entries: Entry[] }>[] = []
  const sends: DeferredCall<{ entry: Entry }>[] = []
  const uploads: Record<string, unknown>[] = []
  const { store, connect, send, update } = storeWithStream(t, async (method, params) => {
    const body = params as Record<string, unknown>
    if (method === 'threadEntries') return new Promise<{ entries: Entry[] }>((reply, reject) => reads.push({ body, reply, reject }))
    if (method === 'send' || method === 'sendToExpectedThread') return new Promise<{ entry: Entry }>((reply, reject) => sends.push({ body, reply, reject }))
    if (method === 'upload' || method === 'uploadToExpectedThread') {
      uploads.push(body)
      return {}
    }
    return hostHello
  })
  const threadId = 'thread'
  const thread = { botId: 'a', taskId: 'task' }
  const row = (id: string, rev: number, text: string): Entry => ({
    ...restoredEntry(id, rev, text), botId: threadId, seq: rev,
  })
  const discarded = row('discarded', 125, 'Written after the backup')
  const retained = row('retained', 21, 'Available in the backup')
  await connect(130, 1)
  update('a', 128, 'idle')
  t.after(store.watchThread(threadId))
  const firstRead = store.loadThread('a', threadId)
  await nextTurn()
  reads[0]!.reply({ entries: [retained, discarded] })
  await firstRead
  assert.deepEqual(store.threadEntriesOf(threadId), [retained, discarded])

  const staleReadRejected = assert.rejects(store.loadThread('a', threadId), /Try again/)
  store.sendToThread(thread, threadId, reportText, { files: [reportFile], nonce: reportNonce })
  await nextTurn()
  const local = store.threadEntriesOf(threadId).find((entry) => entry.id === `local-${reportNonce}`)!
  assert.equal(local.data.status, 'sending')
  assert.equal(sends.length, 1)

  await connect(24, 0)
  await nextTurn()
  send({ type: 'hello', hostId: 'host', rev: 24, catchUp: 1 })
  update('a', 23, 'idle')
  const pending = () => store.threadEntriesOf(threadId).find((entry) => entry.id === local.id)
  assert.deepEqual(store.threadEntriesOf(threadId).map(({ id }) => id), [local.id])
  assert.equal(pending()?.data.status, 'failed')

  reads[1]!.reply({ entries: [retained, discarded] })
  sends[0]!.reply({ entry: { ...local, id: 'abandoned-send', rev: 131, data: { ...local.data, status: 'sent' } } })
  await staleReadRejected
  await nextTurn()
  assert.deepEqual(store.threadEntriesOf(threadId).map(({ id }) => id), [local.id])
  assert.equal(store.lastError, null)

  const restoredRead = store.loadThread('a', threadId)
  await nextTurn()
  reads[2]!.reply({ entries: [retained] })
  assert.deepEqual(await restoredRead, [retained])
  store.resendToThread(thread, pending()!)
  await nextTurn()
  assert.deepEqual(sends.map(({ body }) => [body.expectedThreadId, body.clientNonce]), [[threadId, reportNonce], [threadId, reportNonce]])
  assert.equal(sends[1]!.body.text, reportText)
  assert.deepEqual(uploads.map(({ expectedThreadId }) => expectedThreadId), [threadId, threadId])
  assert.equal(uploads[1]!.data, uploads[0]!.data)
  sends[1]!.reply({ entry: { ...local, id: 'restored-send', seq: 22, rev: 25, data: { ...local.data, status: 'sent' } } })
  await nextTurn()
  assert.deepEqual(store.threadEntriesOf(threadId).map(({ id }) => id), [retained.id, 'restored-send'])
})

test('a restore drops thread messages read ahead of the chat stream', { timeout: 5000 }, async (t) => {
  const threadId = 'thread'
  const retained = { ...restoredEntry('retained', 21, 'In the backup'), botId: threadId }
  const discarded = { ...restoredEntry('discarded', 125, 'After the backup'), botId: threadId, seq: 2 }
  let entries = [retained, discarded]
  const { store, connect, send, update, requests } = storeWithStream(t, async (method) =>
    method === 'threadEntries' ? { entries } : hostHello)
  t.after(() => storage.clear())
  await connect(23, 1)
  update('a', 23, 'idle')
  t.after(store.watchThread(threadId))
  await store.loadThread('a', threadId)
  assert.deepEqual(store.threadEntriesOf(threadId), entries)

  entries = [retained]
  await connect(24, 0)
  await nextTurn()
  if (requests.length === 3) {
    send({ type: 'hello', hostId: 'host', rev: 24, catchUp: 1 })
    update('a', 23, 'idle')
  }
  await store.loadThread('a', threadId)
  assert.deepEqual(store.threadEntriesOf(threadId), [retained])
  assert.deepEqual(requests, [0, 23, 0])
})

test('a thread send receipt arriving before a restore hello preserves the draft', { timeout: 5000 }, async (t) => {
  const reads: DeferredCall<{ entries: Entry[] }>[] = []
  const sends: DeferredCall<{ entry: Entry }>[] = []
  const { store, connect, drop, requests, send, update } = storeWithStream(t, async (method, params) => {
    const body = params as Record<string, unknown>
    if (method === 'threadEntries') return new Promise<{ entries: Entry[] }>((reply, reject) => reads.push({ body, reply, reject }))
    if (method === 'send' || method === 'sendToExpectedThread') return new Promise<{ entry: Entry }>((reply, reject) => sends.push({ body, reply, reject }))
    return method === 'upload' || method === 'uploadToExpectedThread' ? {} : hostHello
  })
  const thread = { botId: 'a', taskId: 'task' }
  const threadId = 'thread'
  await connect(130, 1)
  update('a', 128, 'idle')
  t.after(store.watchThread(threadId))
  store.sendToThread(thread, threadId, reportText, { files: [reportFile], nonce: reportNonce })
  await nextTurn()
  const [local] = store.threadEntriesOf(threadId)
  assert.ok(local)
  const staleRead = store.loadThread(thread.botId, threadId)
  const rejected = assert.rejects(staleRead, /Try again/)
  await nextTurn()
  const entry: Entry = { ...local, id: 'abandoned-send', seq: 3, rev: 131, data: { ...local.data, status: 'sent' } }
  drop()
  sends[0]!.reply({ entry })
  reads[0]!.reply({ entries: [entry] })
  await rejected
  await nextTurn()

  await connect(24, 0)
  await nextTurn()
  assert.deepEqual(requests, [0, 128, 0])
  send({ type: 'hello', hostId: 'host', rev: 24, catchUp: 1 })
  update('a', 23, 'idle')
  assert.deepEqual(store.threadEntriesOf(threadId), [{ ...local, data: { ...local.data, status: 'failed' } }])
  store.resendToThread(thread, store.threadEntriesOf(threadId)[0]!)
  await nextTurn()
  assert.equal(sends.length, 2)
  assert.equal(sends[1]!.body.clientNonce, reportNonce)
  assert.equal(store.lastError, null)
})

for (const source of ['reply', 'stream', 'reply then removal', 'reply then echo', 'old stream', 'interrupted resend'] as const) {
  test(`thread Resend keeps the payload and checks removal on the current link (${source})`, async (t) => {
    const track = t.mock.method(analytics, 'track', () => {})
    if (source === 'interrupted resend') t.mock.timers.enable({ apis: ['setTimeout'] })
    const writes: { method: string; body: Record<string, unknown> }[] = []
    const replies: DeferredCall<{ entry: Entry }>[] = []
    let history: Entry[] = []
    const { store, connect, send, update } = storeWithStream(t, async (method, params) => {
      const body = params as Record<string, unknown>
      if (method === 'threadEntries') return { entries: history }
      if (method === 'upload' || method === 'uploadToExpectedThread') {
        writes.push({ method, body })
        return {}
      }
      if (method === 'send' || method === 'sendToExpectedThread') {
        writes.push({ method, body })
        return new Promise<{ entry: Entry }>((reply, reject) => replies.push({ body, reply, reject }))
      }
      return hostHello
    })
    const thread = { botId: 'a', taskId: 'task' }
    const threadId = 'original'
    await connect(130, source === 'reply then echo' ? 2 : 1)
    update('a', 128, 'idle')
    const close = store.watchThread(threadId)
    store.sendToThread(thread, threadId, reportText, { files: [reportFile], nonce: reportNonce })
    await nextTurn()
    const local = store.threadEntriesOf(threadId).at(-1)!
    const live = { ...restoredEntry('saved', 131, reportText, reportNonce), botId: threadId }
    const removed = { ...live, rev: 132, data: { ...live.data, removed: true } }
    const emitEntry = (entry: Entry) => send({ type: 'threadEntry', thread: threadId, entry })
    if (source === 'reply') {
      replies[0]!.reject(new HostError(400, 'Send not confirmed'))
      await nextTurn()
      store.resendToThread(thread, store.threadEntriesOf(threadId).at(-1)!)
      await nextTurn()
      assert.equal(replies[1]?.body.clientNonce, reportNonce, 'ambiguous failure keeps the nonce')
      replies[1]!.reply({ entry: removed })
    } else if (source === 'reply then removal' || source === 'reply then echo') {
      replies[0]!.reply({ entry: live })
      await nextTurn()
      assert.deepEqual(store.threadEntriesOf(threadId), [live], 'the reply already replaced the local row')
      if (source === 'reply then echo') {
        emitEntry(removed)
        assert.deepEqual(store.threadEntriesOf(threadId), [live], 'a tombstone during catch-up cannot revoke the reply')
        emitEntry({ ...removed, rev: live.rev })
        assert.deepEqual(store.threadEntriesOf(threadId), [live], 'a tombstone must be newer than the reply')
        emitEntry(live)
        emitEntry(removed)
        assert.deepEqual(store.threadEntriesOf(threadId), [removed], 'a streamed send is not offered for Resend after deletion')
        close()
        return
      }
      close()
      emitEntry({ ...removed, id: 'other-send' })
      emitEntry({ ...removed, seq: 2 })
      assert.deepEqual(store.threadEntriesOf(threadId), [], 'the nonce alone cannot match a removal')
      emitEntry(removed)
      emitEntry(removed)
      const reports = track.mock.calls.flatMap(({ arguments: args }) => args)
        .filter(({ event }) => event === 'thread_send_reply_superseded_by_removal')
      assert.deepEqual(reports, [{ event: 'thread_send_reply_superseded_by_removal' }])
    } else {
      emitEntry(removed)
      replies[0]!.reply({ entry: live })
    }
    await nextTurn()
    if (source !== 'reply then removal') close()
    const failed = { ...local, data: { ...local.data, status: 'failed' } }
    assert.deepEqual(store.threadEntriesOf(threadId), [failed])
    t.after(store.watchThread(threadId))
    history = [live]
    await store.loadThread(thread.botId, threadId)
    assert.deepEqual(store.threadEntriesOf(threadId), [failed], 'an older page cannot settle the failed send')
    if (source === 'old stream') await connect(133, 0)

    store.resendToThread(thread, failed)
    await nextTurn()
    assert.deepEqual(writes.slice(-2).map(({ method }) => method), ['uploadToExpectedThread', 'sendToExpectedThread'])
    assert.ok(writes.every(({ body }) => body.expectedThreadId === threadId && body.taskId === thread.taskId && body.botId === thread.botId))
    assert.equal(writes.at(-2)?.body.data, writes[0]!.body.data)
    const retry = replies.at(-1)!
    assert.equal(retry.body.text, reportText)
    assert.notEqual(writes.at(-2)?.body.uploadId, writes[0]!.body.uploadId)
    assert.deepEqual(retry.body.attachments, [writes.at(-2)?.body.uploadId])
    const nonce = retry.body.clientNonce
    assert.equal(nonce === reportNonce, source === 'old stream')
    if (source === 'old stream') return
    if (source === 'interrupted resend') {
      const attempt = writes.slice()
      await connect(133, 0)
      retry.reject(new HostError(0, 'Send connection closed'))
      await nextTurn()
      t.mock.timers.tick(500)
      await nextTurn()
      assert.deepEqual(writes, attempt, 'the replacement cannot replay on a different stream')
      const pending = store.threadEntriesOf(threadId).at(-1)
      assert.equal(pending?.data.status, 'failed')
      assert.equal(pending?.data.clientNonce, nonce, 'an uncertain write keeps its nonce for an explicit retry')
      assert.deepEqual(pending?.data.attachments, [reportAttachment])
      return
    }

    send({ type: 'threadEntry', thread: threadId, entry: { ...live, rev: 133 } })
    assert.equal(store.threadEntriesOf(threadId).at(-1)?.data.clientNonce, nonce, 'the old row cannot settle the replacement')
    const resent = { ...restoredEntry('resent', 134, reportText, String(nonce)), botId: threadId, seq: 2 }
    retry.reply({ entry: resent })
    await nextTurn()
    assert.equal(store.threadEntriesOf(threadId).at(-1)?.id, resent.id)
    assert.equal(store.threadEntriesOf(threadId).some((entry) => entry.id === local.id && !entry.data.removed), false)
  })
}

for (const timing of ['event first', 'reply first', 'catch-up'] as const) {
  test(`editing a thread send before its live acknowledgement only refills the composer (recall ${timing})`, async (t) => {
    const track = t.mock.method(analytics, 'track', () => {})
    const thread = { botId: 'a', taskId: 'task' }
    const threadId = 'original'
    const draftKey = `${thread.botId}/thread/${thread.taskId}`
    const writes: { method: string; body: Record<string, unknown> }[] = []
    const sends: DeferredCall<{ entry: Entry }>[] = []
    const recalls: DeferredCall<RecallAnswer>[] = []
    const { store, connect, send } = storeWithStream(t, async (method, params) => {
      const body = params as Record<string, unknown>
      if (method === 'upload' || method === 'send' || method === 'recallQueuedForEdit') writes.push({ method, body })
      if (method === 'send') return new Promise<{ entry: Entry }>((reply, reject) => sends.push({ body, reply, reject }))
      if (method === 'recallQueuedForEdit') return new Promise<RecallAnswer>((reply, reject) => recalls.push({ body, reply, reject }))
      return { ...hostHello, version: '2.59.1' }
    }, `recalling-pending-send-${timing}`)
    await connect(130, 0)
    send(writableThread(threadId, 130))
    t.after(store.watchThread(threadId))
    store.sendToThread(thread, threadId, reportText, { files: [reportFile], nonce: reportNonce })
    await nextTurn()
    const id = writes[0]?.body.uploadId
    assert.ok(typeof id === 'string')
    const attachment = { ...reportAttachment, id }
    assert.deepEqual(sends[0]?.body, { ...thread, expectedThreadId: threadId, text: reportText, clientNonce: reportNonce, attachments: [id] })
    const queued: Entry = {
      ...restoredEntry('saved', 131, reportText, reportNonce), botId: threadId,
      data: { text: reportText, clientNonce: reportNonce, status: 'queued', attachments: [attachment] },
    }
    sends[0]!.reply({ entry: queued })
    await nextTurn()
    const [row] = store.threadEntriesOf(threadId)
    assert.deepEqual(row, queued, 'the send reply makes Edit available without a threadEntry acknowledgement')

    const draft = 'More notes'
    const draftFile = { ...reportFile, id: 'draft-file' }
    await store.draftFiles.ready
    store.composerDrafts.set(draftKey, draft)
    store.draftFiles.set(draftKey, [draftFile])
    assert.equal(store.recallQueued(row!, { thread, draftKey }), true, store.threadDraftStatus(draftKey))
    await nextTurn()
    assert.deepEqual(recalls[0]?.body, { ...thread, expectedThreadId: threadId, entryId: queued.id, via: 'button', draftMerged: true })
    const recalled: Entry = { ...queued, rev: 132, data: { ...queued.data, status: 'cancelled', removed: true, recalled: 1710000000000 } }
    const emit = (entry: Entry) => send({ type: 'threadEntry', thread: threadId, entry })
    emit({ ...recalled, rev: queued.rev })
    assert.deepEqual(store.threadEntriesOf(threadId), [queued], 'a recall must be newer than the send reply')
    if (timing === 'event first') emit(recalled)
    recalls[0]!.reply({ text: reportText, attachments: [attachment] })
    await nextTurn()
    if (timing === 'catch-up') await connect(recalled.rev, 1)
    if (timing !== 'event first') emit(recalled)
    assert.deepEqual(store.threadEntriesOf(threadId), [recalled], 'the first recall settles the old send')
    emit(recalled)
    emit(queued)

    const edited = `${reportText}\n\n${draft}`
    assert.equal(store.composerDrafts.get(draftKey), edited)
    const files = store.draftFiles.get(draftKey)
    assert.deepEqual(files, [{ ...attachment, uploaded: true, data: reportFile.data }, draftFile])
    assert.deepEqual(store.threadEntriesOf(threadId), [recalled], 'the old send must not acquire a Resend row')
    assert.equal(store.composerDrafts.get(thread.botId), '')
    assert.deepEqual(writes.map(({ method }) => method), ['upload', 'send', 'recallQueuedForEdit'])
    const tracked = track.mock.calls.flatMap(({ arguments: args }) => args)
    assert.equal(tracked.some(({ event }) => event === 'thread_send_reply_superseded_by_removal'), false)

    await connect(130, 0)
    assert.deepEqual(store.threadEntriesOf(threadId), [], 'a restore cannot recover the recalled send as another draft')
    assert.equal(store.composerDrafts.get(draftKey), edited)
    assert.deepEqual(store.draftFiles.get(draftKey), files)
  })
}

async function startThreadEdit(t: TestContext, { legacy = false, text = reportText, beforeEditSave }: {
  legacy?: boolean; text?: string; beforeEditSave?: () => Promise<void>;
} = {}) {
  const thread = { botId: 'a', taskId: 'task' }
  const threadId = 'original-thread'
  const draftKey = 'a/thread/task'
  const computer = 'restored-thread-edit'
  const original: Entry = {
    ...restoredEntry('original-entry', 129, text, reportNonce), botId: threadId, seq: 12,
    data: { text, clientNonce: reportNonce, status: 'queued', attachments: [reportAttachment] },
  }
  const calls: { method: string; body: Record<string, unknown> }[] = []
  const reads: DeferredCall<{ entries: Entry[] }>[] = []
  const fileReads: DeferredCall<{ data: string; size: number }>[] = []
  const recalls: DeferredCall<RecallAnswer>[] = []
  const uploads: DeferredCall<object>[] = []
  const sends: DeferredCall<{ entry: Entry }>[] = []
  const pages: DeferredCall<{ threads: object[]; more: boolean }>[] = []
  const savedFiles = new Map<string, unknown>()
  let threadHistory: Entry[] | undefined
  const setThreadHistory = (entries: Entry[]) => { threadHistory = entries }
  const shelf: DraftFileShelf = {
    load: async () => structuredClone([...savedFiles]),
    put: async (key, value) => {
      if (!Array.isArray(value)) await beforeEditSave?.()
      savedFiles.set(key, structuredClone(value))
    },
    delete: async (key) => { savedFiles.delete(key) },
    clear: async () => { savedFiles.clear() },
  }
  const open = () => {
    const connection = storeWithStream(t, async (method, raw) => {
      const body = raw as Record<string, unknown>
      switch (method) {
        case 'history':
          calls.push({ method, body })
          return new Promise<{ entries: Entry[] }>((reply, reject) => reads.push({ body, reply, reject }))
        case 'readUpload':
          calls.push({ method, body })
          return new Promise<{ data: string; size: number }>((reply, reject) => fileReads.push({ body, reply, reject }))
        case 'recallQueued':
        case 'recallQueuedForEdit':
          calls.push({ method, body })
          return new Promise<RecallAnswer>((reply, reject) => recalls.push({ body, reply, reject }))
        case 'uploadToExpectedThread':
        case 'upload':
          calls.push({ method, body })
          return new Promise<object>((reply, reject) => uploads.push({ body, reply, reject }))
        case 'sendToExpectedThread':
        case 'send':
          calls.push({ method, body })
          return new Promise<{ entry: Entry }>((reply, reject) => sends.push({ body, reply, reject }))
        case 'threadEntries':
          return { entries: threadHistory ?? [] }
        case 'olderThreads':
          return new Promise<{ threads: object[]; more: boolean }>((reply, reject) => pages.push({ body, reply, reject }))
        default:
          return { ...hostHello, version: legacy ? '2.59.1' : '2.63.0', minApp: legacy ? MIN_HOST : '2.62.0', computerId: computer, threadKeepDays: 30 }
      }
    }, computer, '2.63.0')
    connection.store.draftFiles = new DraftFiles(shelf, () => assert.fail('draft files lost'), () => assert.fail('draft files not saved'))
    let unwatch: (() => void) | undefined = connection.store.watchThread(threadId)
    const closeOriginal = () => { unwatch?.(); unwatch = undefined }
    t.after(closeOriginal)
    return { ...connection, closeOriginal }
  }
  t.after(() => storage.clear())
  const previous = open()
  await previous.connect(130, 1, 'host', computer)
  previous.send(writableThread(threadId, 128))
  const emit = (entry: Entry) => previous.send({ type: 'threadEntry', thread: threadId, entry })
  emit(original)
  assert.equal(previous.store.recallQueued(original, { thread, draftKey }), true)
  await nextTurn()
  assert.deepEqual(recalls[0]?.body, { ...thread, expectedThreadId: threadId, entryId: original.id, via: 'button', draftMerged: false })
  return { open, previous, original, emit, setThreadHistory, calls, reads, fileReads, recalls, uploads, sends, pages, thread, threadId, draftKey, computer }
}

async function recalledEdit(t: TestContext, options?: Parameters<typeof startThreadEdit>[1]) {
  const fixture = await startThreadEdit(t, options)
  const { open, previous, original, emit, recalls, threadId, draftKey, computer } = fixture
  const draft = 'Edited report'
  recalls[0]!.reply({ text: reportText, attachments: [reportAttachment] })
  emit({ ...original, rev: 131, data: { ...original.data, removed: true, recalled: 1 } })
  await nextTurn()
  assert.equal(previous.store.composerDrafts.get(draftKey), reportText)
  previous.store.composerDrafts.set(draftKey, draft)
  const files = previous.store.draftFiles.get(draftKey)
  assert.deepEqual(files, [{ ...reportAttachment, uploaded: true, data: new Uint8Array() }])
  const acceptRestore = async () => {
    const epoch = previous.store.syncEpoch
    await previous.connect(129, 0, 'host', computer)
    await nextTurn()
    previous.send({ type: 'hello', hostId: 'host', computerId: computer, rev: 129, catchUp: 1 })
    previous.send(writableThread(threadId, 128))
    assert.ok(previous.store.syncEpoch > epoch)
    assert.deepEqual(previous.requests, [0, 131, 0])
    return previous
  }
  const reopen = async (host = 'host', authenticatedComputerId = computer) => {
    previous.store.retire()
    const next = open()
    await next.connect(129, 1, host, authenticatedComputerId)
    next.send(writableThread(threadId, 128))
    await next.store.draftFiles.ready
    return next
  }
  return { ...fixture, acceptRestore, reopen, draft, files }
}

for (const timing of ['while disconnected', 'during catch-up', 'before a rewind'] as const) {
  test(`a successful Edit reply waits for the original accepted mirror (${timing})`, async (t) => {
    const track = t.mock.method(analytics, 'track', (_event: AnalyticsEvent) => {})
    const text = '  first line\n\n🙂\n '
    const { previous, emit, original, thread, threadId, draftKey, computer, calls, reads, recalls, sends } = await startThreadEdit(t, { text })
    const { store, drop, connect, send } = previous
    const existing = '  still writing\n '
    const existingFiles = [{ ...reportFile, id: 'existing', uploaded: true }]
    store.composerDrafts.set(draftKey, existing)
    store.draftFiles.set(draftKey, existingFiles)
    if (timing === 'before a rewind') emit({ ...original, rev: 131, data: { ...original.data, removed: true, recalled: 1 } })
    drop(new HostError(0, 'Events stream disconnected'))
    if (timing === 'during catch-up') await connect(131, 1, 'host', computer)
    recalls[0]!.reply({ text, attachments: [reportAttachment] })
    await nextTurn()
    assert.equal(store.composerDrafts.get(draftKey), existing)
    assert.equal(store.draftFiles.get(draftKey), existingFiles)
    assert.deepEqual(store.composerDrafts.threadRecalls(draftKey), [])
    assert.deepEqual(calls.map(({ method }) => method), ['recallQueuedForEdit'])

    if (timing === 'before a rewind') {
      const epoch = store.syncEpoch
      await connect(129, 0, 'host', computer)
      await nextTurn()
      send({ type: 'hello', hostId: 'host', computerId: computer, rev: 129, catchUp: 1 })
      assert.ok(store.syncEpoch > epoch)
    } else if (timing === 'while disconnected') await connect(131, 1, 'host', computer)
    send(writableThread(threadId, timing === 'before a rewind' ? 129 : 131))
    await nextTurn()

    const edited = `${text}\n\n${existing}`
    const files = store.draftFiles.get(draftKey)
    assert.equal(store.composerDrafts.get(draftKey), edited)
    assert.deepEqual(files, [{ ...reportAttachment, uploaded: true, data: new Uint8Array() }, ...existingFiles])
    assert.deepEqual(store.composerDrafts.threadRecalls(draftKey), [
      { ...thread, threadId, computerId: computer, hostId: 'host', entryId: original.id, seq: original.seq },
    ])
    send(writableThread(threadId, 132))
    await nextTurn()
    assert.equal(store.composerDrafts.get(draftKey), edited, 'the receipt cannot refill twice')
    assert.equal(store.draftFiles.get(draftKey), files)
    assert.deepEqual(track.mock.calls.map(({ arguments: [event] }) => event), [{ event: 'thread_recall_recovered_after_reconnect' }])
    assert.deepEqual(calls.map(({ method }) => method), ['recallQueuedForEdit'], 'recovery makes no blind retry')

    const submit = () => store.submitThreadDraft(thread, threadId, draftKey, edited, files)
    const checking = submit()
    assert.deepEqual(reads[0]?.body, { botId: threadId, beforeSeq: original.seq + 1, limit: 1 })
    reads[0]!.reply({ entries: timing === 'before a rewind' ? [original] : [] })
    if (timing === 'before a rewind') {
      await nextTurn()
      assert.deepEqual(recalls[1]?.body, { ...thread, expectedThreadId: threadId, entryId: original.id, via: 'button', draftMerged: true })
      recalls[1]!.reply({ text, attachments: [reportAttachment] })
    }
    assert.equal(await checking, false)
    assert.equal(sends.length, 0)
    assert.equal(store.composerDrafts.get(draftKey), edited)
    assert.equal(await submit(), true)
    assert.equal(calls.at(-1)?.method, 'sendToExpectedThread')
    assert.deepEqual(sends[0]?.body, {
      ...thread, expectedThreadId: threadId, text: edited.trim(), clientNonce: sends[0]?.body.clientNonce,
      attachments: [reportAttachment.id, existingFiles[0]!.id],
    })
    await connect(133, 0, 'host', computer)
    assert.equal(store.composerDrafts.get(draftKey), '', 'a later catch-up cannot refill the submitted draft')
    assert.deepEqual(store.draftFiles.get(draftKey), [])
    assert.equal(track.mock.calls.filter(({ arguments: [event] }) => event.event === 'thread_recall_recovered_after_reconnect').length, 1)
  })
}

test('a fresh thread Edit sends recalled and new files only through guarded writes', async (t) => {
  const { previous, original, thread, threadId, draftKey, draft, files, calls, uploads, sends, reads } = await recalledEdit(t)
  const { store } = previous
  assert.equal(store.draftFiles.savedThreadEdits.size, 0, 'an uninterrupted recall refills instead of parking')
  const added = [...files, reportFile]
  store.draftFiles.set(draftKey, added)
  const submitted = store.submitThreadDraft(thread, threadId, draftKey, draft, added)
  await nextTurn()
  assert.deepEqual(calls.map(({ method }) => method), ['recallQueuedForEdit', 'uploadToExpectedThread'])
  const uploadId = uploads[0]?.body.uploadId
  assert.ok(typeof uploadId === 'string' && uploadId)
  assert.deepEqual(uploads[0]?.body, {
    ...thread, expectedThreadId: threadId, uploadId, name: reportFile.name, data: 'AEH/', offset: 0, done: true,
  })
  uploads[0]!.reply({})
  assert.equal(await submitted, true)
  assert.equal(reads.length, 0)
  assert.deepEqual(calls.map(({ method }) => method), ['recallQueuedForEdit', 'uploadToExpectedThread', 'sendToExpectedThread'])
  assert.deepEqual(sends[0]?.body, {
    ...thread, expectedThreadId: threadId, text: draft, clientNonce: sends[0]?.body.clientNonce,
    attachments: [reportAttachment.id, uploadId],
  })
  const saved: Entry = {
    ...original, id: 'edited-entry', seq: 13, rev: 132,
    data: { ...original.data, text: draft, clientNonce: String(sends[0]?.body.clientNonce), attachments: [reportAttachment, { ...reportAttachment, id: uploadId }] },
  }
  sends[0]!.reply({ entry: saved })
  await nextTurn()
  assert.deepEqual(store.threadEntriesOf(threadId).find(({ id }) => id === saved.id), saved)
  assert.equal(store.composerDrafts.get(draftKey), '')
})

test('reopening before the first guarded reply keeps the attempted edit and bytes under its original nonce', async (t) => {
  const { previous: { store }, reopen, thread, threadId, draftKey, draft, files, uploads, sends, reads } = await recalledEdit(t)
  const added = [...files, reportFile]
  store.draftFiles.set(draftKey, added)
  const submitting = store.submitThreadDraft(thread, threadId, draftKey, draft, added)
  await nextTurn()
  uploads[0]!.reply({})
  assert.equal(await submitting, true)
  const original = sends[0]!.body
  assert.ok(original.clientNonce)
  await nextTurn()

  const { store: reopened } = await reopen()
  const held = reopened.threadEntriesOf(threadId).find(({ data }) => data.clientNonce === original.clientNonce)
  assert.equal(held?.data.text, draft, 'the composer was cleared but the attempted text must survive')
  assert.equal(held?.data.status, 'failed')
  assert.equal(sends.length, 1, 'reopening never dispatches automatically')

  const newer = { ...reportFile, id: 'next-file', data: Uint8Array.of(5) }
  reopened.composerDrafts.set(draftKey, 'Newer typing')
  reopened.draftFiles.set(draftKey, [newer])
  reopened.resendToThread(thread, held!)
  assert.equal(reads.length, 1)
  reads[0]!.reply({ entries: [] })
  await nextTurn()
  assert.equal(sends.length, 1, 'a restored retry checks the original first')
  reopened.resendToThread(thread, held!)
  await nextTurn()
  assert.equal(uploads[1]?.body.data, 'AEH/', 'the newly attached file must retain its exact bytes on disk')
  uploads[1]!.reply({})
  await nextTurn()
  assert.deepEqual(sends[1]?.body, { ...original, attachments: [reportAttachment.id, uploads[1]!.body.uploadId] })
  sends[1]!.reply({ entry: {
    ...restoredEntry('edited-entry', 132, draft, String(original.clientNonce)), botId: threadId, seq: 13,
  } })
  await nextTurn()
  assert.equal(reopened.composerDrafts.get(draftKey), 'Newer typing')
  assert.deepEqual(reopened.draftFiles.get(draftKey), [newer])
  assert.ok(reopened.threadEntriesOf(threadId).some(({ id }) => id === 'edited-entry'))
})

test('a recalled edit waits for its durable copy and does not consume input changed during the write', async (t) => {
  let finishSave!: () => void
  const commit = new Promise<void>((resolve) => { finishSave = resolve })
  t.after(finishSave)
  let started = false
  const { previous: { store }, reopen, thread, threadId, draftKey, draft, files, sends } = await recalledEdit(t, {
    beforeEditSave: () => { started = true; return commit },
  })
  const pending = store.submitThreadDraft(thread, threadId, draftKey, draft, files)
  await nextTurn()
  assert.ok(started)
  assert.equal(sends.length, 0)
  assert.equal(store.composerDrafts.get(draftKey), draft)
  assert.deepEqual(store.draftFiles.get(draftKey), files)

  const newer = [reportFile]
  store.composerDrafts.set(draftKey, 'Changed while saving')
  store.draftFiles.set(draftKey, newer)
  finishSave()
  assert.equal(await pending, false)
  const { store: reopened } = await reopen()
  assert.equal(reopened.composerDrafts.get(draftKey), 'Changed while saving')
  assert.deepEqual(reopened.draftFiles.get(draftKey), newer)
  assert.deepEqual(reopened.threadEntriesOf(threadId), [])
  assert.equal(sends.length, 0)
})

async function storeWithUnreadableDraftClaim(t: TestContext, text = '') {
  const thread = { botId: 'a', taskId: 'task' }
  const threadId = 'original-thread'
  const draftKey = 'a/thread/task'
  const computer = 'claimed-draft'
  const nonce = 'saved-edit'
  const origin = { ...thread, threadId, computerId: computer, hostId: 'host', entryId: 'original', seq: 12 }
  const key = `codync-drafts-v1-${JSON.stringify(['local', computer])}`
  storage.set(key, JSON.stringify([[draftKey, text, [origin], nonce]]))
  t.after(() => void storage.delete(key))
  const draftCalls: string[] = []
  const fixture = storeWithStream(t, async (method) => {
    if (/^(send|upload|recall|history)/.test(method)) draftCalls.push(method)
    if (method === 'deleteBot') throw new HostError(409, 'Delete refused')
    return { ...hostHello, computerId: computer }
  }, computer)
  const { store, connect, send } = fixture
  const saved = new Map<string, unknown>([
    [draftKey, [reportFile]],
    [`/recalled-thread-send/${nonce}`, { nonce, text, files: [reportFile], recalls: [origin], createdAt: 1 }],
  ])
  const attempts: Array<{ succeed: () => void; fail: () => void }> = []
  const lost: number[] = []
  const shelf = new DraftFiles({
    load: () => new Promise((resolve, reject) => {
      const snapshot = structuredClone([...saved])
      attempts.push({ succeed: () => resolve(snapshot), fail: () => reject(new Error('shelf unavailable')) })
    }),
    put: async (key, value) => { saved.set(key, value) },
    delete: async (key) => { saved.delete(key) },
    clear: () => assert.fail('recovery must not erase the shelf'),
  }, (files) => lost.push(files), () => assert.fail('save failed'))
  store.draftFiles = shelf
  attempts[0]!.fail()
  t.after(store.watchThread(threadId))
  await connect(130, 1, 'host', computer)
  send(writableThread(threadId, 130))
  await shelf.ready
  // This assertion uses the status the composer already rendered at the published head.
  assert.match(store.threadDraftStatus(draftKey) ?? '', /Couldn't restore the saved draft/)
  return { ...fixture, thread, threadId, draftKey, nonce, shelf, saved, attempts, lost, draftCalls }
}

test('only a confirmed bot deletion filters recovered drafts on that shelf', async (t) => {
  const { store, send, update, thread, threadId, draftKey, nonce, shelf, saved, attempts, draftCalls } =
    await storeWithUnreadableDraftClaim(t, 'Keep this edit')
  update('deleted', 131, 'idle')
  saved.set('deleted', [reportFile])
  saved.set('deleted/thread/task', [reportFile])
  saved.set('/recalled-thread-send/deleted', {
    nonce: 'deleted', text: 'Deleted edit', files: [reportFile], createdAt: 1,
    recalls: [{ botId: 'deleted', taskId: 'task', threadId: 'deleted-thread', computerId: store.computer.id,
      hostId: 'host', entryId: 'original', seq: 12 }],
  })
  store.composerDrafts.set('deleted', 'Deleted draft')
  store.delete(store.bots.get(thread.botId)!)
  await nextTurn()
  assert.equal(store.lastError, 'Delete refused')
  assert.equal(store.composerDrafts.get(draftKey), 'Keep this edit')
  assert.ok(store.bots.has(thread.botId))

  send({ type: 'bot', bot: { id: 'deleted', rev: 132, deleted: true } })
  assert.equal(store.composerDrafts.get('deleted'), '')
  const retry = store.retryThreadDraft(thread, threadId)
  attempts[1]!.succeed()
  await retry
  assert.equal(shelf.hasLoaded, true)
  assert.deepEqual(shelf.get('deleted'), [])
  assert.deepEqual(shelf.get('deleted/thread/task'), [])
  assert.deepEqual([...saved.keys()], [`/recalled-thread-send/${nonce}`])
  assert.deepEqual([...shelf.savedThreadEdits.keys()], [nonce])
  assert.deepEqual(store.threadEntriesOf('deleted-thread'), [])
  assert.equal(store.threadEntriesOf(threadId)[0]?.data.text, 'Keep this edit')
  assert.deepEqual(draftCalls, [])
})

test('an unreadable attachment-only draft claim is visible and can recover without sending', async (t) => {
  const { store, send, thread, threadId, draftKey, nonce, shelf, attempts, lost, draftCalls } = await storeWithUnreadableDraftClaim(t)
  assert.equal(store.threadDraftStatus('other/thread/task'), undefined)
  assert.equal(store.composerDrafts.get(draftKey), '')
  assert.deepEqual(shelf.get(draftKey), [])
  assert.ok(store.canRetryThreadDraft(thread, threadId))
  const failed = store.retryThreadDraft(thread, threadId)
  const duplicate = store.retryThreadDraft(thread, threadId)
  assert.equal(attempts.length, 2, 'only one read is in flight')
  attempts[1]!.fail()
  await Promise.all([failed, duplicate])
  assert.deepEqual(lost, [0, 0])
  await store.forgetEmptyThreadDraft(draftKey)
  assert.ok(store.composerDrafts.claimsEdit(draftKey, nonce))
  assert.ok(store.canRetryThreadDraft(thread, threadId))

  const receipt = { ...restoredEntry('accepted-edit', 131, '', nonce), botId: threadId, seq: 13 }
  send({ type: 'threadEntry', thread: threadId, entry: receipt })
  const retry = store.retryThreadDraft(thread, threadId)
  assert.ok(store.composerDrafts.claimsEdit(draftKey, nonce))
  attempts[2]!.succeed()
  await retry
  await nextTurn()
  assert.equal(store.draftFiles, shelf)
  assert.equal(store.threadDraftStatus(draftKey), undefined)
  assert.equal(store.composerDrafts.hasEditClaim(draftKey), false)
  assert.deepEqual(store.threadEntriesOf(threadId), [receipt], 'the already delivered edit is reconciled, not added as a second row')
  assert.deepEqual(draftCalls, [])
})

test('an offline thread with unresolved storage keeps the exact local draft without allowing send', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const text = '  /plan Review the report\n\nKeep this line.  '
  const { store, drop, thread, threadId, draftKey, nonce, shelf, attempts, draftCalls } =
    await storeWithUnreadableDraftClaim(t, text)
  drop(new HostError(0, 'Host offline'))
  await nextTurn()
  t.mock.timers.tick(5000)
  assert.ok(store.isOffline)
  assert.ok(store.threadDraftRestorePending(draftKey))
  assert.equal(store.canRetryThreadDraft(thread, threadId), false)
  await store.retryThreadDraft(thread, threadId)
  assert.equal(attempts.length, 1, 'offline recovery cannot read the shelf')
  assert.equal(await store.submitThreadDraft(thread, threadId, draftKey, text, shelf.get(draftKey)), false)
  assert.equal(store.composerDrafts.get(draftKey), text)
  assert.ok(store.composerDrafts.claimsEdit(draftKey, nonce))
  assert.deepEqual(draftCalls, [])
})

test('a moved task ignores an in-flight draft read and a fresh retry preserves newer input', async (t) => {
  const text = 'Edited report'
  const { store, send, thread, threadId, draftKey, nonce, shelf, attempts, draftCalls } = await storeWithUnreadableDraftClaim(t, text)
  const stale = store.retryThreadDraft(thread, threadId)
  assert.equal(await store.submitThreadDraft(thread, threadId, draftKey, text, shelf.get(draftKey)), false)
  send(writableThread('new-thread', 131))
  attempts[1]!.succeed()
  await stale
  assert.equal(shelf.hasLoaded, false)
  assert.ok(store.composerDrafts.claimsEdit(draftKey, nonce))
  assert.equal(store.threadEntriesOf(threadId).length, 0)
  assert.equal(store.threadEntriesOf('new-thread').length, 0)
  assert.equal(store.canRetryThreadDraft(thread, threadId), false)

  send(writableThread(threadId, 132))
  const retry = store.retryThreadDraft(thread, threadId)
  const newer = { ...reportFile, id: 'newer' }
  store.composerDrafts.set(draftKey, 'Newer typing')
  shelf.set(draftKey, [newer])
  attempts[2]!.succeed()
  await retry
  assert.equal(store.composerDrafts.get(draftKey), 'Newer typing')
  assert.ok(shelf.get(draftKey).includes(newer))
  assert.equal(store.threadEntriesOf(threadId).find((entry) => entry.data.clientNonce === nonce)?.data.status, 'failed')
  assert.deepEqual(draftCalls, [])
})

test('an interrupted edit returned in history stays available for explicit retry after reopening', async (t) => {
  const { previous: { store }, reopen, setThreadHistory, thread, threadId, draftKey, draft, files, sends, reads } = await recalledEdit(t)
  assert.equal(await store.submitThreadDraft(thread, threadId, draftKey, draft, files), true)
  const nonce = String(sends[0]!.body.clientNonce)
  const failed: Entry = {
    ...restoredEntry('interrupted-edit', 130, draft, nonce), botId: threadId, seq: 13,
    data: { text: draft, clientNonce: nonce, status: 'failed', attachments: [reportAttachment] },
  }
  const { store: reopened } = await reopen()
  setThreadHistory([failed])
  await reopened.loadThread(thread.botId, threadId)

  const retry = reopened.threadEntriesOf(threadId).find((entry) => entry.rev === 0 && entry.data.clientNonce === nonce)
  assert.equal(retry?.data.text, draft)
  assert.equal(retry?.data.status, 'failed')
  assert.deepEqual(retry?.data.attachments?.map(({ id }) => id), [reportAttachment.id])
  assert.equal(sends.length, 1, 'reading history must not resend the edit')

  reopened.resendToThread(thread, retry!)
  assert.equal(reads.length, 1, 'retry first checks the original recall on this stream')
  reads[0]!.reply({ entries: [] })
  await nextTurn()
  reopened.resendToThread(thread, retry!)
  await nextTurn()
  assert.equal(sends.length, 2)
  assert.notEqual(sends[1]!.body.clientNonce, nonce, 'a confirmed failed row needs a fresh nonce for retry')
  assert.deepEqual(sends[1]!.body.attachments, [reportAttachment.id])
})

test('reopening after an early guarded reply keeps the edit until live delivery', async (t) => {
  const { previous: { store }, reopen, thread, threadId, draftKey, draft, files, uploads, sends } = await recalledEdit(t)
  const added = [...files, reportFile]
  store.draftFiles.set(draftKey, added)
  const submitting = store.submitThreadDraft(thread, threadId, draftKey, draft, added)
  await nextTurn()
  uploads[0]!.reply({})
  assert.equal(await submitting, true)
  const nonce = String(sends[0]!.body.clientNonce)
  const row: Entry = {
    ...restoredEntry('accepted-edit', 132, draft, nonce), botId: threadId, seq: 13,
    data: { text: draft, clientNonce: nonce, status: 'sent' },
  }
  sends[0]!.reply({ entry: row })
  await nextTurn()
  assert.deepEqual(store.threadEntriesOf(threadId).find(({ id }) => id === row.id), row)

  const reopened = await reopen()
  assert.equal(reopened.store.threadEntriesOf(threadId)[0]?.data.clientNonce, nonce)
  assert.equal(reopened.store.threadEntriesOf(threadId)[0]?.data.status, 'failed')
  assert.deepEqual(reopened.store.draftFiles.savedThreadEdits.get(nonce)?.files[1]?.data, reportFile.data)
  const queued = { ...row, rev: 131, data: { ...row.data, status: 'queued' } }
  reopened.send({ type: 'threadEntry', thread: threadId, entry: queued })
  await nextTurn()
  assert.deepEqual(reopened.store.threadEntriesOf(threadId), [queued])
  reopened.store.retire()
  const waiting = await reopen()
  assert.equal(waiting.store.threadEntriesOf(threadId)[0]?.data.clientNonce, nonce, 'a live queue entry is not delivery')
  waiting.send({ type: 'threadEntry', thread: threadId, entry: row })
  await nextTurn()
  assert.deepEqual(waiting.store.threadEntriesOf(threadId), [row])
  waiting.store.retire()
  const again = await reopen()
  assert.deepEqual(again.store.threadEntriesOf(threadId), [], 'live delivery can remove the durable edit')
  assert.equal(sends.length, 1)
})

async function storeWithDeferredUnqueue(t: TestContext) {
  const thread = { botId: 'a', taskId: 'task' }
  const threadId = 'thread'
  const queued: Entry = {
    ...restoredEntry('waiting', 131, reportText, reportNonce), botId: threadId, seq: 12,
    data: { text: reportText, clientNonce: reportNonce, status: 'queued', attachments: [reportAttachment] },
  }
  const removals: DeferredCall<object>[] = []
  const history: DeferredCall<{ entries: Entry[] }>[] = []
  let page: Entry[] | Promise<Entry[]> = []
  const pageReads: unknown[] = []
  const fixture = storeWithStream(t, async (method, raw) => {
    if (method === 'unqueue') {
      return new Promise<object>((reply, reject) => removals.push({ body: raw as Record<string, unknown>, reply, reject }))
    }
    if (method === 'history') {
      return new Promise<{ entries: Entry[] }>((reply, reject) => history.push({ body: raw as Record<string, unknown>, reply, reject }))
    }
    if (method === 'threadEntries') {
      pageReads.push(raw)
      return { entries: await page }
    }
    return hostHello
  })
  const { store, connect, send } = fixture
  t.after(store.watchThread(threadId))
  await connect(130, 1)
  send(writableThread(threadId, 128))
  const emit = (entry: Entry) => send({ type: 'threadEntry', rev: entry.rev, thread: threadId, entry })
  emit(queued)
  const entries = () => store.threadEntriesOf(threadId)
  return { ...fixture, thread, queued, removals, history, emit, entries, pageReads, setPage: (rows: Entry[] | Promise<Entry[]>) => { page = rows } }
}

test('a refused thread removal leaves the queued entry intact', async (t) => {
  const { store, thread, queued, removals, entries } = await storeWithDeferredUnqueue(t)
  store.unqueue(queued, thread)
  await nextTurn()
  assert.deepEqual(removals[0]?.body, { ...thread, entryId: queued.id })

  const refusal = "that message isn't waiting any more"
  removals[0]!.reject(new HostError(400, refusal))
  await nextTurn()
  assert.equal(store.lastError, refusal)
  assert.deepEqual(entries(), [queued], 'refusal must leave the original revision and message visible')
  assert.equal(store.threadUnqueuePending(queued), false)
  store.unqueue(queued, thread)
  assert.equal(removals.length, 2, 'an explicit retry is allowed')
  removals[1]!.reply({})
})

test('a thread removal needs a Host entry update, not just an RPC acknowledgement', async (t) => {
  const { store, thread, queued, removals, history, emit, entries } = await storeWithDeferredUnqueue(t)
  store.unqueue(queued, thread)
  await nextTurn()
  assert.deepEqual(entries(), [queued], 'pending feedback does not change the transcript')
  assert.equal(store.threadUnqueuePending(queued), true)
  store.unqueue(queued, thread)
  await nextTurn()
  assert.equal(removals.length, 1, 'a pending removal cannot be submitted again')

  removals[0]!.reply({})
  await nextTurn()
  assert.deepEqual(entries(), [queued], 'the actor may not remove the message after accepting the command')
  assert.equal(store.threadUnqueuePending(queued), false, 'the row is actionable when the request is over')
  assert.equal(history.length, 0, 'an uninterrupted stream does not need recovery')

  const removed = { ...queued, rev: 132, data: { ...queued.data, status: 'cancelled', removed: true } }
  emit(removed)
  assert.deepEqual(entries(), [removed], 'only the Host removal marks the row removed')
})

for (const outcome of ['early acknowledgement', 'late acknowledgement', 'lost reply'] as const) {
  test(`a thread removal is recovered after catch-up skips it (${outcome})`, { timeout: 5000 }, async (t) => {
    t.mock.timers.enable({ apis: ['setTimeout'] })
    const { store, thread, queued, removals, history, entries, setPage, drop, nextStream } = await storeWithDeferredUnqueue(t)
    store.unqueue(queued, thread)
    if (outcome === 'early acknowledgement') {
      removals[0]!.reply({})
      await nextTurn()
    }
    const next = nextStream()
    drop(new HostError(0, 'Events stream disconnected'))
    await nextTurn()
    t.mock.timers.tick(1000)
    const receive = await next
    receive({ type: 'hello', hostId: 'host', rev: 632, catchUp: 1 })
    if (outcome === 'late acknowledgement') removals[0]!.reply({})
    if (outcome === 'lost reply') removals[0]!.reject(new HostError(0, 'Unqueue response disconnected'))
    assert.deepEqual(entries(), [queued])
    assert.equal(history.length, 0, 'wait for the replacement stream to finish catch-up')
    receive({ type: 'icons', icons: {} })
    await nextTurn()

    const newer = Array.from({ length: 500 }, (_, i): Entry => ({
      ...queued, id: `later-${i}`, seq: queued.seq + i + 1, rev: 133 + i, data: { text: 'Later', status: 'sent' },
    }))
    setPage(newer)
    await store.loadThread(thread.botId, queued.botId)
    assert.deepEqual(entries(), [queued, ...newer], 'absence from the newest page is not proof')
    const older = { ...queued, id: 'preceding-message', seq: queued.seq - 1, rev: 130 }
    history[0]?.reply({ entries: outcome === 'lost reply' ? [older] : [] })
    await nextTurn()

    assert.deepEqual(entries().filter((row) => !row.data.removed), newer)
    assert.deepEqual(history.map(({ body }) => body), [{ botId: queued.botId, beforeSeq: queued.seq + 1, limit: 1 }])
    assert.equal(removals.length, 1, 'recovery never sends Remove again')
    assert.equal(store.threadUnqueuePending(queued), false)

    setPage([queued, ...newer.slice(0, -1)])
    await store.loadThread(thread.botId, queued.botId)
    assert.deepEqual(entries().filter((row) => !row.data.removed), newer, 'the old revision cannot revive the removed row')
  })
}

test('a replacement stream applies the exact sent row and ignores stale absence from an older stream', async (t) => {
  const { store, thread, queued, connect, removals, history, entries } = await storeWithDeferredUnqueue(t)
  store.unqueue(queued, thread)
  removals[0]!.reply({})
  await nextTurn()
  await connect(133, 0)
  await connect(134, 0)
  history[0]?.reply({ entries: [] })
  await nextTurn()
  assert.deepEqual(entries(), [queued])

  const sent: Entry = { ...queued, rev: 134, data: { ...queued.data, status: 'sent' } }
  history[1]?.reply({ entries: [sent] })
  await nextTurn()
  assert.deepEqual(entries(), [sent])
  assert.equal(removals.length, 1)
})

test('a replacement stream applies the exact cancelled row without reviving its queue copy', async (t) => {
  const { store, thread, queued, connect, removals, history, entries, setPage } = await storeWithDeferredUnqueue(t)
  store.unqueue(queued, thread)
  removals[0]!.reply({})
  await nextTurn()
  await connect(133, 0)

  const cancelled = { ...queued, rev: 133, data: { ...queued.data, status: 'cancelled' } }
  history[0]!.reply({ entries: [cancelled] })
  await nextTurn()
  assert.deepEqual(entries(), [cancelled])

  setPage([queued])
  await store.loadThread(thread.botId, queued.botId)
  assert.deepEqual(entries(), [cancelled])
  assert.equal(removals.length, 1)
})

test('an unrelated, malformed, or stale point read does not confirm a thread removal', async (t) => {
  const { store, thread, queued, connect, removals, history, entries } = await storeWithDeferredUnqueue(t)
  store.unqueue(queued, thread)
  removals[0]!.reply({})
  await nextTurn()

  const preceding = { ...queued, id: 'earlier', seq: queued.seq - 1 }
  const unconfirmed = [
    [{ ...queued, id: 'another-row' }],
    [{ ...preceding, botId: 'another-thread' }],
    [{ ...preceding, kind: '' }],
    [{ ...queued, rev: queued.rev - 1, data: { status: 'cancelled' } }],
    [{ ...queued, id: 'newer', seq: queued.seq + 1 }],
    [preceding, queued],
  ]
  for (const [index, rows] of unconfirmed.entries()) {
    await connect(133 + index, 0)
    history[index]!.reply({ entries: rows })
    await nextTurn()
    assert.deepEqual(entries(), [queued])
  }
  assert.equal(removals.length, 1)
})

test('a replacement stream keeps the exact queued row actionable', async (t) => {
  const { store, thread, queued, connect, removals, history, entries } = await storeWithDeferredUnqueue(t)
  store.unqueue(queued, thread)
  removals[0]!.reply({})
  await nextTurn()
  await connect(133, 0)
  const waiting = { ...queued, rev: 133 }
  history[0]!.reply({ entries: [waiting] })
  await nextTurn()
  assert.deepEqual(entries(), [waiting])
  assert.equal(store.threadUnqueuePending(waiting), false)
  store.unqueue(waiting, thread)
  assert.equal(removals.length, 2)
  removals[1]!.reply({})
})

test('a thread removal still queued at reconnect is checked again without another write', async (t) => {
  const { store, thread, queued, connect, removals, history, emit, entries } = await storeWithDeferredUnqueue(t)
  store.unqueue(queued, thread)
  removals[0]!.reply({})
  await nextTurn()
  for (const waiting of [queued, { ...queued, rev: 134 }]) {
    await connect(waiting.rev + 1, 0)
    assert.equal(history.length, 1)
    history.shift()!.reply({ entries: [waiting] })
    await nextTurn()
    assert.deepEqual(entries(), [waiting])
    assert.equal(store.threadUnqueuePending(waiting), false)
  }
  emit({ ...queued, rev: 136 })
  await connect(137, 0)
  assert.equal(history.length, 1)
  history.shift()!.reply({ entries: [] })
  await nextTurn()
  assert.deepEqual(entries().filter(row => !row.data.removed), [])
  await connect(138, 0)
  assert.equal(history.length, 0)
  assert.equal(removals.length, 1)
})

test('a late thread page bringing back a removed queued row is checked on the next reconnect', async (t) => {
  const { store, thread, queued, connect, removals, history, emit, entries, pageReads, setPage } = await storeWithDeferredUnqueue(t)
  store.unqueue(queued, thread)
  removals[0]!.reply({})
  await nextTurn()
  await connect(133, 0)

  const reordered = { ...queued, rev: 134 }
  let deliverPage!: (rows: Entry[]) => void
  setPage(new Promise<Entry[]>((resolve) => { deliverPage = resolve }))
  const loading = store.loadThread(thread.botId, queued.botId)
  await nextTurn()
  assert.deepEqual(pageReads, [{ botId: thread.botId, threadId: queued.botId }])
  history[0]!.reply({ entries: [] })
  await nextTurn()
  assert.deepEqual(entries().filter((row) => !row.data.removed), [])

  deliverPage([reordered])
  await loading
  assert.deepEqual(entries(), [reordered], 'a higher revision can still reach the mirror')
  await connect(135, 0)
  const lookup = { botId: queued.botId, beforeSeq: queued.seq + 1, limit: 1 }
  assert.deepEqual(history.map(({ body }) => body), [lookup, lookup])
  history[1]!.reply({ entries: [] })
  await nextTurn()
  assert.deepEqual(entries().filter((row) => !row.data.removed), [])

  await connect(136, 0)
  assert.equal(history.length, 2, 'the hidden row needs no new read')

  const live = { ...queued, rev: 137 }
  emit(live)
  assert.deepEqual(entries(), [live], 'newer live updates are still accepted')
  await connect(138, 0)
  assert.deepEqual(history[2]?.body, lookup, 'skipping a hidden row does not forget the removal')
  const sent: Entry = { ...live, rev: 138, data: { ...live.data, status: 'sent' } }
  history[2]!.reply({ entries: [sent] })
  await nextTurn()
  assert.deepEqual(entries(), [sent], 'the exact nonqueued row wins')
  assert.equal(removals.length, 1, 'recovery does not repeat Remove')
})

test('an exact absence cannot erase a newer queued event', async (t) => {
  const { store, thread, queued, connect, removals, history, emit, entries } = await storeWithDeferredUnqueue(t)
  store.unqueue(queued, thread)
  removals[0]!.reply({})
  await nextTurn()
  await connect(133, 0)
  const waiting = { ...queued, rev: 134 }
  emit(waiting)
  assert.equal(history.length, 1)
  history[0]!.reply({ entries: [] })
  await nextTurn()
  assert.deepEqual(entries(), [waiting])
  assert.equal(store.threadUnqueuePending(waiting), false)
})

test('an exact absence is ignored when catch-up moves the task to another thread', async (t) => {
  const { store, thread, queued, connect, removals, history, entries, send } = await storeWithDeferredUnqueue(t)
  store.unqueue(queued, thread)
  removals[0]!.reply({})
  await nextTurn()
  await connect(133, 0)
  assert.equal(history.length, 1)
  send(writableThread('another-thread', 134))
  history[0]!.reply({ entries: [] })
  await nextTurn()
  assert.deepEqual(entries(), [queued])
  assert.equal(removals.length, 1)
})

test('a foreign computer cannot confirm a thread removal on the old host', async (t) => {
  const { store, thread, queued, connect, removals, history, entries } = await storeWithDeferredUnqueue(t)
  store.unqueue(queued, thread)
  removals[0]!.reply({})
  await nextTurn()
  await connect(133, 0, 'host', 'another-computer')
  assert.equal(history.length, 0)
  assert.deepEqual(entries(), [queued])
})

test('a newer sent entry survives a late thread removal acknowledgement', async (t) => {
  const { store, thread, queued, removals, emit, entries } = await storeWithDeferredUnqueue(t)
  store.unqueue(queued, thread)
  await nextTurn()
  const sent = { ...queued, rev: 132, data: { ...queued.data, status: 'sent' } }
  emit(sent)
  removals[0]!.reply({})
  await nextTurn()
  assert.deepEqual(entries(), [sent])
  assert.equal(store.threadUnqueuePending(sent), false)
})

test('a late thread removal refusal cannot revive a newer Host removal', async (t) => {
  const { store, thread, queued, removals, emit, entries } = await storeWithDeferredUnqueue(t)
  store.unqueue(queued, thread)
  await nextTurn()
  const removed = { ...queued, rev: 132, data: { ...queued.data, status: 'cancelled', removed: true } }
  emit(removed)
  removals[0]!.reject(new HostError(400, "that message isn't waiting any more"))
  await nextTurn()
  assert.deepEqual(entries(), [removed])
  assert.equal(store.threadUnqueuePending(queued), false)
})

test('a late thread removal refusal cannot affect the replacement event stream', async (t) => {
  const { store, thread, queued, connect, removals, emit, entries } = await storeWithDeferredUnqueue(t)
  store.unqueue(queued, thread)
  await nextTurn()

  await connect(queued.rev, 0)
  const waiting = { ...queued, rev: 132 }
  emit(waiting)
  assert.equal(store.threadUnqueuePending(waiting), false, 'the old request does not block the new stream')
  store.unqueue(waiting, thread)
  await nextTurn()
  assert.equal(removals.length, 2)

  removals[0]!.reject(new HostError(400, 'old stream refusal'))
  await nextTurn()
  assert.deepEqual(entries(), [waiting])
  assert.equal(store.lastError, null)
  assert.equal(store.threadUnqueuePending(waiting), true, 'the old request cannot clear the new one')

  removals[1]!.reply({})
  await nextTurn()
  assert.deepEqual(entries(), [waiting])
  assert.equal(store.threadUnqueuePending(waiting), false)
})

test('a live removal discards an edited message without restoring it for retry', async (t) => {
  const { previous: { store }, reopen, emit, thread, threadId, draftKey, draft, files, sends } = await recalledEdit(t)
  assert.equal(await store.submitThreadDraft(thread, threadId, draftKey, draft, files), true)
  const nonce = String(sends[0]!.body.clientNonce)
  const queued: Entry = {
    ...restoredEntry('edited-entry', 132, draft, nonce), botId: threadId, seq: 13,
    data: { text: draft, clientNonce: nonce, status: 'queued', attachments: [reportAttachment] },
  }
  sends[0]!.reply({ entry: queued })
  emit(queued)
  await nextTurn()
  assert.ok(store.draftFiles.savedThreadEdits.has(nonce))

  store.unqueue(queued, thread)
  emit({ ...queued, rev: 133, data: { ...queued.data, status: 'cancelled', removed: true } })
  await nextTurn()
  assert.deepEqual(store.threadEntriesOf(threadId).filter((entry) => !entry.data.removed), [])
  assert.equal(store.draftFiles.savedThreadEdits.has(nonce), false)

  const { store: reopened } = await reopen()
  assert.deepEqual(reopened.threadEntriesOf(threadId), [])
  assert.equal(sends.length, 1)
})

test('a stopped edited message in accepted history clears the saved retry', async (t) => {
  const { previous: { store }, reopen, setThreadHistory, thread, threadId, draftKey, draft, files, sends } = await recalledEdit(t)
  assert.equal(await store.submitThreadDraft(thread, threadId, draftKey, draft, files), true)
  const nonce = String(sends[0]!.body.clientNonce)
  const stopped: Entry = {
    ...restoredEntry('stopped-edit', 133, draft, nonce), botId: threadId, seq: 13,
    data: { text: draft, clientNonce: nonce, status: 'cancelled', attachments: [reportAttachment] },
  }
  const { store: reopened } = await reopen()
  assert.ok(reopened.draftFiles.savedThreadEdits.has(nonce))
  setThreadHistory([stopped])
  await reopened.loadThread(thread.botId, threadId)
  await nextTurn()

  assert.deepEqual(reopened.threadEntriesOf(threadId).filter((entry) => !entry.data.removed), [stopped])
  assert.equal(reopened.draftFiles.savedThreadEdits.has(nonce), false)
  assert.equal(sends.length, 1)
})


test('a same-host rewind restores an unconfirmed edit even below an unrelated revision', async (t) => {
  const { previous, thread, threadId, draftKey, draft, files, sends, computer } = await recalledEdit(t)
  const { store } = previous
  assert.equal(await store.submitThreadDraft(thread, threadId, draftKey, draft, files), true)
  const nonce = String(sends[0]!.body.clientNonce)
  const row = { ...restoredEntry('accepted-edit', 132, draft, nonce), botId: threadId, seq: 13 }
  sends[0]!.reply({ entry: row })
  await nextTurn()
  previous.update('other', 150, 'idle', null)

  const epoch = store.syncEpoch
  await previous.connect(135, 0, 'host', computer)
  assert.ok(store.syncEpoch > epoch)
  const retry = store.threadEntriesOf(threadId).find((entry) => entry.rev === 0 && entry.data.clientNonce === nonce)
  assert.equal(retry?.data.text, draft)
  assert.equal(retry?.data.status, 'failed')
  assert.equal(sends.length, 1)
})

test('retry after reopening checks the earlier edit row before sending with a rotated nonce', async (t) => {
  const { previous: { store }, reopen, thread, threadId, draftKey, draft, files, sends, reads } = await recalledEdit(t)
  assert.equal(await store.submitThreadDraft(thread, threadId, draftKey, draft, files), true)
  const first = String(sends[0]!.body.clientNonce)
  const row: Entry = { ...restoredEntry('first-edit', 130, draft, first), botId: threadId, seq: 13 }
  sends[0]!.reply({ entry: { ...row, rev: 132, data: { ...row.data, removed: true, status: 'cancelled' } } })
  await nextTurn()
  const failed = store.threadEntriesOf(threadId).find((entry) => entry.rev === 0 && entry.data.clientNonce === first)
  assert.ok(failed)
  store.resendToThread(thread, failed)
  await nextTurn()
  const rotated = sends[1]?.body.clientNonce
  assert.ok(rotated && rotated !== first)

  const reopened = await reopen()
  const retry = reopened.store.threadEntriesOf(threadId).find((entry) => entry.rev === 0 && entry.data.clientNonce === rotated)
  assert.ok(retry)
  reopened.store.resendToThread(thread, retry)
  await nextTurn()
  assert.deepEqual(reads[0]?.body, { botId: threadId, beforeSeq: row.seq + 1, limit: 1 })
  reads[0]!.reply({ entries: [row] })
  await nextTurn()
  assert.deepEqual(reopened.store.threadEntriesOf(threadId), [row])
  assert.equal(sends.length, 2, 'a restored earlier edit must stop the new retry')

  reopened.send({ type: 'threadEntry', thread: threadId, entry: row })
  await nextTurn()
  reopened.store.retire()
  const again = await reopen()
  assert.deepEqual(again.store.threadEntriesOf(threadId), [], 'live confirmation also settles an earlier nonce')
})

for (const host of ['host', 'replacement-host']) {
  test(`a reopened edit is reconciled only by its original host's history (${host})`, async (t) => {
    const { previous: { store }, reopen, setThreadHistory, thread, threadId, draftKey, draft, files, sends } = await recalledEdit(t)
    assert.equal(await store.submitThreadDraft(thread, threadId, draftKey, draft, files), true)
    const nonce = String(sends[0]?.body.clientNonce)
    const entry = { ...restoredEntry('accepted-edit', 130, draft, nonce), botId: threadId, seq: 13 }
    const { store: reopened } = await reopen(host)
    assert.equal(reopened.threadEntriesOf(threadId).some(({ data }) => data.clientNonce === nonce), host === 'host')
    reopened.composerDrafts.set(draftKey, 'New typing')
    reopened.draftFiles.set(draftKey, [reportFile])
    setThreadHistory([entry])
    await reopened.loadThread(thread.botId, threadId)
    assert.deepEqual(reopened.threadEntriesOf(threadId), [entry])
    assert.equal(reopened.composerDrafts.get(draftKey), 'New typing')
    assert.deepEqual(reopened.draftFiles.get(draftKey), [reportFile])
    assert.equal(sends.length, 1)
    if (host === 'host') {
      reopened.retire()
      const again = await reopen()
      assert.equal(again.store.threadEntriesOf(threadId)[0]?.data.clientNonce, nonce, 'history alone does not clear the outbox')
      again.send({ type: 'threadEntry', thread: threadId, entry })
      await nextTurn()
      assert.deepEqual(again.store.threadEntriesOf(threadId), [entry])
    }
  })
}

for (const unsupported of [true, false]) {
  test(`a refused thread recall leaves the queued original and other drafts alone (${unsupported ? 'old Host' : 'guard rejection'})`, async (t) => {
    const { previous: { store }, original, thread, threadId, draftKey, calls, recalls } = await startThreadEdit(t, { legacy: unsupported })
    store.composerDrafts.set(draftKey, 'unrelated draft')
    store.draftFiles.set(draftKey, [reportFile])
    store.composerDrafts.set(thread.botId, 'chat draft')
    recalls[0]!.reject(unsupported ? new HostError(404, 'unknown method') : new HostError(400, 'The task changed threads'))
    await nextTurn()
    assert.deepEqual(calls.map(({ method }) => method), ['recallQueuedForEdit'])
    assert.deepEqual(store.threadEntriesOf(threadId), [original])
    assert.equal(store.composerDrafts.get(draftKey), 'unrelated draft')
    assert.deepEqual(store.draftFiles.get(draftKey), [reportFile])
    assert.deepEqual(store.composerDrafts.threadRecalls(draftKey), [])
    assert.equal(store.draftFiles.savedThreadEdits.size, 0)
    assert.equal(store.composerDrafts.get(thread.botId), 'chat draft')
    assert.match(store.threadDraftStatus(draftKey) ?? '', unsupported ? /Update Codync/ : /confirm/)
  })
}

test('an old Host cannot re-recall an original brought back by a backup', async (t) => {
  const { acceptRestore, original, draft, files, reads, recalls, calls, thread, threadId, draftKey } = await recalledEdit(t)
  const { store } = await acceptRestore()
  const checking = store.submitThreadDraft(thread, threadId, draftKey, draft, files)
  reads[0]!.reply({ entries: [original] })
  await nextTurn()
  recalls[1]!.reject(new HostError(404, 'unknown method'))
  assert.equal(await checking, false)
  assert.deepEqual(calls.map(({ method }) => method), ['recallQueuedForEdit', 'history', 'recallQueuedForEdit'])
  assert.equal(store.composerDrafts.get(draftKey), draft)
  assert.deepEqual(store.draftFiles.get(draftKey), files)
  assert.match(store.threadDraftStatus(draftKey) ?? '', /Update Codync/)
})

for (const restored of [false, true]) {
  for (const addedFile of [false, true]) {
    test(`a refused guarded ${addedFile ? 'upload' : 'send'} keeps the ${restored ? 'restored' : 'fresh'} Edit`, async (t) => {
      const { previous, thread, threadId, computer, draftKey, draft, files, calls, reads, uploads, sends } = await recalledEdit(t)
      const { store, connect } = previous
      if (restored) await connect(131, 0, 'host', computer)
      const attached = addedFile ? [...files, reportFile] : files
      store.draftFiles.set(draftKey, attached)
      const submit = () => store.submitThreadDraft(thread, threadId, draftKey, draft, attached)
      if (restored) {
        const checking = submit()
        reads[0]!.reply({ entries: [] })
        assert.equal(await checking, false)
      }
      const sending = submit()
      await nextTurn()
      const method = addedFile ? 'uploadToExpectedThread' : 'sendToExpectedThread'
      const expected = ['recallQueuedForEdit', ...(restored ? ['history'] : []), method]
      assert.deepEqual(calls.map((call) => call.method), expected)
      const refused = restored ? new HostError(404, 'unknown method') : new HostError(400, 'The task changed threads')
      if (addedFile) {
        uploads[0]!.reject(refused)
        assert.equal(await sending, false)
        assert.equal(sends.length, 0)
        assert.equal(store.composerDrafts.get(draftKey), draft)
        assert.deepEqual(store.draftFiles.get(draftKey), attached)
        assert.match(store.threadDraftStatus(draftKey) ?? '', restored ? /Update Codync/ : /confirm/)
      } else {
        assert.equal(await sending, true, 'a send refusal stays in the outbox')
        sends[0]!.reject(refused)
        await nextTurn()
        assert.match(store.lastError ?? '', restored ? /Update Codync/ : /changed threads/)
        const failed = store.threadEntriesOf(threadId).find(({ data }) => data.status === 'failed')
        assert.equal(failed?.data.text, draft)
        assert.deepEqual(failed?.data.attachments, [reportAttachment])
        store.resendToThread(thread, failed!)
        await nextTurn()
        assert.deepEqual(calls.map((call) => call.method), [...expected, method])
        assert.deepEqual(sends[1]?.body, sends[0]?.body, 'explicit retry uses the same target, nonce, text and files')
      }
    })
  }
}

for (const outcome of ['queued', 'sent', 'absent', 'unconfirmed', 'steered'] as const) {
  test(`an edited draft checks its exact original after an accepted restore (${outcome})`, async (t) => {
    const track = t.mock.method(analytics, 'track', (_event: AnalyticsEvent) => {})
    const { acceptRestore, original, draft, files, reads, recalls, sends, thread, threadId, draftKey } = await recalledEdit(t)
    const { store } = await acceptRestore()
    const submit = () => store.submitThreadDraft(thread, threadId, draftKey, draft, store.draftFiles.get(draftKey))
    const check = submit()
    assert.deepEqual(reads[0]?.body, { botId: threadId, beforeSeq: original.seq + 1, limit: 1 })
    assert.equal(sends.length, 0)
    if (outcome === 'unconfirmed') reads[0]!.reject(new HostError(0, 'History unavailable'))
    else if (outcome === 'absent') reads[0]!.reply({ entries: [{ ...original, id: 'same-text-different-entry' }] })
    else reads[0]!.reply({ entries: [outcome === 'sent' ? { ...original, data: { ...original.data, status: 'sent' } } : original] })
    if (outcome === 'queued' || outcome === 'steered') {
      await nextTurn()
      assert.deepEqual(recalls[1]?.body, { ...thread, expectedThreadId: threadId, entryId: original.id, via: 'button', draftMerged: true })
      recalls[1]!.reply(outcome === 'steered' ? { refused: 'sending' } : { text: reportText, attachments: [reportAttachment] })
    }
    assert.equal(await check, false)
    assert.equal(store.composerDrafts.get(draftKey), draft)
    assert.deepEqual(store.draftFiles.get(draftKey), files)
    assert.equal(sends.length, 0, 'checking does not submit')
    const blockedReports = track.mock.calls.map(({ arguments: [event] }) => event)
      .filter(({ event }) => event === 'restored_thread_draft_delivery_blocked')
    if (outcome === 'queued' || outcome === 'absent') {
      assert.deepEqual(blockedReports, [])
      assert.match(store.threadDraftStatus(draftKey) ?? '', /Press Send/)
      assert.equal(await submit(), true)
      assert.equal(sends.length, 1)
      assert.deepEqual(sends[0]?.body, { ...thread, expectedThreadId: threadId, text: draft, clientNonce: sends[0]?.body.clientNonce, attachments: [reportAttachment.id] })
      assert.notEqual(sends[0]?.body.clientNonce, reportNonce)
      assert.equal(store.composerDrafts.get(draftKey), '')
      assert.deepEqual(store.composerDrafts.threadRecalls(draftKey), [])
    } else {
      assert.deepEqual(blockedReports, [{ event: 'restored_thread_draft_delivery_blocked' }])
      assert.match(store.threadDraftStatus(draftKey) ?? '', outcome === 'sent' ? /already sent/ : /confirm/)
      assert.equal(recalls.length, outcome === 'steered' ? 2 : 1)
    }
  })
}

for (const outcome of ['sent', 'queued', 'unconfirmed', 'replacement Host', 'different computer'] as const) {
  test(`reopening an edited draft does not trust persisted recall confirmation (${outcome})`, async (t) => {
    const { reopen, computer, original, draft, files, calls, reads, recalls, sends, thread, threadId, draftKey } = await recalledEdit(t)
    const { store } = await reopen(outcome === 'replacement Host' ? 'replacement' : 'host', outcome === 'different computer' ? 'another' : computer)
    assert.equal(store.composerDrafts.get(draftKey), draft)
    assert.deepEqual(store.draftFiles.get(draftKey), files)
    const submit = store.submitThreadDraft(thread, threadId, draftKey, draft, store.draftFiles.get(draftKey))
    if (outcome === 'replacement Host' || outcome === 'different computer') {
      assert.deepEqual(calls.map(({ method }) => method), ['recallQueuedForEdit'])
    } else {
      assert.deepEqual(reads[0]?.body, { botId: threadId, beforeSeq: original.seq + 1, limit: 1 })
      if (outcome === 'unconfirmed') reads[0]!.reject(new HostError(0, 'History unavailable'))
      else reads[0]!.reply({ entries: [outcome === 'sent' ? { ...original, data: { ...original.data, status: 'sent' } } : original] })
      if (outcome === 'queued') {
        await nextTurn()
        assert.equal(recalls[1]?.body.entryId, original.id)
        recalls[1]!.reply({ text: reportText, attachments: [reportAttachment] })
      }
    }
    assert.equal(await submit, false)
    assert.equal(sends.length, 0)
    assert.equal(recalls.length, outcome === 'queued' ? 2 : 1)
    assert.equal(store.composerDrafts.get(draftKey), draft)
    assert.deepEqual(store.draftFiles.get(draftKey), files)
  })
}

for (const change of ['moved task', 'missing task', 'new stream', 're-recall reply after reconnect'] as const) {
  test(`an in-flight original check cannot write across a changed destination (${change})`, async (t) => {
    const { acceptRestore, original, draft, files, reads, recalls, sends, thread, threadId, draftKey, computer } = await recalledEdit(t)
    const { store, send, connect } = await acceptRestore()
    const submit = store.submitThreadDraft(thread, threadId, draftKey, draft, store.draftFiles.get(draftKey))
    if (change === 're-recall reply after reconnect') {
      reads[0]!.reply({ entries: [original] })
      await nextTurn()
      assert.equal(recalls.length, 2)
    }
    if (change === 'moved task' || change === 'missing task') send(writableThread(change === 'moved task' ? 'other-thread' : null, 130))
    else await connect(129, 0, 'host', computer)
    if (change === 're-recall reply after reconnect') recalls[1]!.reply({ text: reportText, attachments: [reportAttachment] })
    else reads[0]!.reply({ entries: [original] })
    assert.equal(await submit, false)
    assert.equal(recalls.length, change === 're-recall reply after reconnect' ? 2 : 1)
    assert.equal(sends.length, 0)
    assert.equal(store.composerDrafts.get(draftKey), draft)
    assert.deepEqual(store.draftFiles.get(draftKey), files)
  })
}

for (const change of ['replacement Host', 'different computer', 'retired account store'] as const) {
  test(`a successful Edit reply cannot fill a different scope (${change})`, async (t) => {
    const track = t.mock.method(analytics, 'track', (_event: AnalyticsEvent) => {})
    const { previous, thread, threadId, draftKey, computer, calls, recalls } = await startThreadEdit(t)
    const { store, connect, send } = previous
    const accept = () => connect(131, 1, change === 'replacement Host' ? 'replacement-host' : 'host',
      change === 'different computer' ? 'another-computer' : computer)
    if (change === 'retired account store') {
      store.retire()
    } else if (change !== 'replacement Host') {
      await accept()
    }
    const reply = () => recalls[0]!.reply({ text: reportText, attachments: [reportAttachment] })
    if (change === 'replacement Host') {
      store.restartStream()
      reply()
      await nextTurn()
      await accept()
    }
    if (change !== 'retired account store') {
      send(writableThread(threadId, 131))
      store.composerDrafts.set(draftKey, 'new scope draft')
      store.draftFiles.set(draftKey, [reportFile])
    }
    if (change !== 'replacement Host') reply()
    await nextTurn()
    assert.equal(store.composerDrafts.get(draftKey), change === 'retired account store' ? '' : 'new scope draft')
    assert.deepEqual(store.composerDrafts.threadRecalls(draftKey), [])
    assert.deepEqual(store.draftFiles.get(draftKey), change === 'retired account store' ? [] : [reportFile])
    assert.equal(store.draftFiles.savedThreadEdits.size, 0)
    assert.equal(store.composerDrafts.get(thread.botId), '')
    assert.deepEqual(track.mock.calls, [])
    assert.deepEqual(calls.map(({ method }) => method), ['recallQueuedForEdit'])
  })
}

for (const restored of [false, true]) {
  test(`a reconnect during an edited draft upload leaves the draft for another check (${restored ? 'restored' : 'fresh'})`, async (t) => {
    const { previous, acceptRestore, computer, draft, files, calls, reads, uploads, sends, thread, threadId, draftKey } = await recalledEdit(t)
    const { store, connect } = restored ? await acceptRestore() : previous
    const largeFile = { ...reportFile, data: new Uint8Array(HostClient.uploadChunk + 1) }
    const allFiles = [...files, largeFile]
    store.draftFiles.set(draftKey, allFiles)
    const submit = () => store.submitThreadDraft(thread, threadId, draftKey, draft, allFiles)
    if (restored) {
      const check = submit()
      reads[0]!.reply({ entries: [] })
      assert.equal(await check, false)
    }
    const delivery = submit()
    await nextTurn()
    assert.equal(calls.at(-1)?.method, 'uploadToExpectedThread')
    assert.equal(uploads[0]?.body.expectedThreadId, threadId)
    assert.equal(uploads[0]?.body.done, false)
    await connect(131, 0, 'host', computer)
    uploads[0]!.reply({})
    assert.equal(await delivery, false)
    assert.equal(uploads.length, 1, 'no next chunk on the replacement stream')
    assert.equal(sends.length, 0)
    assert.equal(store.composerDrafts.get(draftKey), draft)
    assert.deepEqual(store.draftFiles.get(draftKey), allFiles)
  })
}

test('a late Edit waits for the archived target to appear on a current page', async (t) => {
  const { previous: { store, send, connect }, computer, calls, pages, recalls, thread, threadId, draftKey } = await startThreadEdit(t)
  await connect(131, 1, 'host', computer)
  send(writableThread(null, 131))
  recalls[0]!.reply({ text: reportText, attachments: [reportAttachment] })
  await nextTurn()
  assert.equal(store.olderThreads.stale, true)
  assert.equal(store.composerDrafts.get(draftKey), '')
  assert.deepEqual(store.draftFiles.get(draftKey), [])

  store.loadFirstOlderThreads()
  await nextTurn()
  pages[0]!.reply({
    threads: [{ id: thread.taskId, botId: thread.botId, thread: threadId, talk: true, status: 'done', endedAt: 100 }],
    more: false,
  })
  await nextTurn()
  assert.equal(store.composerDrafts.get(draftKey), reportText)
  assert.deepEqual(store.draftFiles.get(draftKey), [{ ...reportAttachment, uploaded: true, data: new Uint8Array() }])
  assert.deepEqual(calls.map(({ method }) => method), ['recallQueuedForEdit'])
})

test('a thread Edit can Send and Resend using current archive pages, not stale rows', async (t) => {
  const { previous: { store, send, connect, drop }, computer, draft, files, calls, reads, sends, pages, thread, threadId, draftKey } = await recalledEdit(t)
  const archived = { id: thread.taskId, botId: thread.botId, thread: threadId, status: 'done', endedAt: 100, talk: true, talkFiles: true }
  const submit = () => store.submitThreadDraft(thread, threadId, draftKey, draft, files)
  await connect(132, 1, 'host', computer)
  send(writableThread(null, 132))
  store.loadFirstOlderThreads()
  await nextTurn()
  assert.deepEqual(pages[0]?.body, {})
  pages[0]!.reply({ threads: [archived], more: true })
  await nextTurn()
  store.loadOlderThreads()
  await nextTurn()
  assert.deepEqual(pages[1]?.body, { before: archived.endedAt })
  drop(new HostError(0, 'The stream dropped during paging'))
  await connect(132, 0, 'host', computer)
  pages[1]!.reply({ threads: [{ ...archived, endedAt: 90 }], more: false })
  await nextTurn()
  assert.equal(store.olderThreads.stale, true)
  assert.deepEqual(store.olderThreads.shown.map(({ thread }) => thread), [threadId])
  assert.equal(await submit(), false)
  assert.deepEqual(calls.map(({ method }) => method), ['recallQueuedForEdit'])

  store.loadFirstOlderThreads()
  await nextTurn()
  pages[2]!.reply({ threads: [archived], more: false })
  await nextTurn()
  const checking = submit()
  assert.equal(reads.length, 1)
  reads[0]!.reply({ entries: [] })
  assert.equal(await checking, false)
  assert.equal(await submit(), true)
  assert.equal(calls.at(-1)?.method, 'sendToExpectedThread')
  assert.equal(sends[0]?.body.expectedThreadId, threadId)
  sends[0]!.reject(new HostError(409, 'The send was refused'))
  await nextTurn()
  const failed = store.threadEntriesOf(threadId).find(({ data }) => data.status === 'failed')
  assert.ok(failed)

  await connect(132, 0, 'host', computer)
  store.resendToThread(thread, failed)
  await nextTurn()
  assert.deepEqual(calls.map(({ method }) => method), ['recallQueuedForEdit', 'history', 'sendToExpectedThread'])
  assert.equal(store.threadEntriesOf(threadId).find(({ id }) => id === failed.id), failed)
  store.loadFirstOlderThreads()
  await nextTurn()
  pages[3]!.reply({ threads: [archived], more: false })
  await nextTurn()
  store.resendToThread(thread, failed)
  assert.equal(reads.length, 2)
  reads[1]!.reply({ entries: [] })
  await nextTurn()
  assert.equal(sends.length, 1)
  store.resendToThread(thread, failed)
  await nextTurn()
  assert.equal(calls.at(-1)?.method, 'sendToExpectedThread')
  assert.deepEqual(sends[1]?.body, sends[0]?.body, 'the guarded explicit retry keeps the original thread and nonce')
})

for (const mismatch of ['owner', 'talk', 'thread', 'superseded by work'] as const) {
  test(`an archived row cannot authorize an Edit draft for the wrong target (${mismatch})`, async (t) => {
    const { previous: { store, connect, send }, computer, draft, files, calls, pages, thread, threadId, draftKey } = await recalledEdit(t)
    const archived = {
      id: thread.taskId, botId: mismatch === 'owner' ? 'other-bot' : thread.botId,
      thread: mismatch === 'thread' ? 'other-thread' : threadId, status: 'done', endedAt: 100, talk: mismatch !== 'talk',
    }
    await connect(132, 1, 'host', computer)
    send(writableThread(null, 132))
    store.loadFirstOlderThreads()
    await nextTurn()
    pages[0]!.reply({ threads: [archived], more: false })
    await nextTurn()
    assert.equal(store.olderThreads.stale, false)
    if (mismatch === 'superseded by work') {
      send(writableThread('other-thread', 133))
      assert.equal(await store.submitThreadDraft(thread, threadId, draftKey, draft, files), false)
      send(writableThread(null, 134))
    }
    assert.equal(await store.submitThreadDraft(thread, threadId, draftKey, draft, files), false)
    assert.deepEqual(calls.map(({ method }) => method), ['recallQueuedForEdit'])
    assert.equal(store.composerDrafts.get(draftKey), draft)
    assert.deepEqual(store.draftFiles.get(draftKey), files)
  })
}

test('an unstreamed edit recovered as Resend still checks its original after a restore', async (t) => {
  const { previous, acceptRestore, original, draft, files, reads, sends, thread, threadId, draftKey } = await recalledEdit(t)
  assert.equal(await previous.store.submitThreadDraft(thread, threadId, draftKey, draft, files), true)
  const nonce = String(sends[0]?.body.clientNonce)
  sends[0]!.reply({
    entry: { ...original, id: 'edited-entry', seq: 13, rev: 132, data: { ...original.data, text: draft, clientNonce: nonce } },
  })
  await nextTurn()
  const { store } = await acceptRestore()
  const pending = store.threadEntriesOf(threadId).find(({ data }) => data.clientNonce === nonce)!
  assert.equal(pending.data.status, 'failed')
  assert.deepEqual(store.movedThreadEdits(thread, threadId), [], 'the original thread already offers Resend')
  store.resendToThread(thread, pending)
  assert.deepEqual(reads[0]?.body, { botId: threadId, beforeSeq: original.seq + 1, limit: 1 })
  reads[0]!.reply({ entries: [{ ...original, data: { ...original.data, status: 'sent' } }] })
  await nextTurn()
  assert.equal(sends.length, 1)
  assert.equal(store.threadEntriesOf(threadId).find(({ id }) => id === pending.id), pending)
  assert.match(store.threadDraftStatus(draftKey) ?? '', /already sent/)
})

test('a failed Edit stays visible from the read-only replacement after closing the original thread', async (t) => {
  const track = t.mock.method(analytics, 'track', (_event: AnalyticsEvent) => {})
  const { previous: { store, send, closeOriginal }, emit, original, draft, files, recalls, sends, calls, thread, threadId, draftKey } = await recalledEdit(t)
  const replacement = 'replacement-thread'
  assert.equal(await store.submitThreadDraft(thread, threadId, draftKey, draft, files), true)
  const another = { ...original, id: 'another-entry', seq: 13, rev: 132,
    data: { text: 'Another queued message', clientNonce: 'another-nonce', status: 'queued' } }
  emit(another)
  assert.equal(store.recallQueued(another, { thread, draftKey }), true)
  await nextTurn()
  recalls[1]!.reply({ text: 'Another edit', attachments: [] })
  emit({ ...another, rev: 133, data: { ...another.data, removed: true, recalled: 1 } })
  await nextTurn()
  assert.equal(await store.submitThreadDraft(thread, threadId, draftKey, 'Another edit', store.draftFiles.get(draftKey)), true)
  store.sendToThread(thread, threadId, 'Not an edit')
  await nextTurn()
  send({ type: 'bot', bot: { id: thread.botId, rev: 134, work: [
    { id: thread.taskId, thread: replacement, status: 'done', talk: false },
    { id: 'other-task', thread: replacement, status: 'done', talk: false },
  ] } })
  send({ type: 'bot', bot: { id: 'other-bot', rev: 135, work: [{ id: thread.taskId, thread: replacement, status: 'done', talk: false }] } })
  assert.deepEqual(store.movedThreadEdits(thread, replacement), [], 'an in-flight send is not a saved failure')
  closeOriginal()
  for (const attempt of sends) attempt.reject(new HostError(409, 'thread moved'))
  await nextTurn()
  const failed = store.threadEntriesOf(threadId)
  assert.equal(failed.length, 3)
  assert.ok(failed.every(({ data }) => data.status === 'failed'))
  store.composerDrafts.set(draftKey, 'replacement draft')
  store.draftFiles.set(draftKey, [reportFile])
  assert.deepEqual(store.movedThreadEdits(thread, replacement), failed.filter(({ data }) => data.text !== 'Not an edit'))
  assert.deepEqual(store.movedThreadEdits(thread, threadId), [])
  assert.deepEqual(store.movedThreadEdits({ ...thread, taskId: 'other-task' }, replacement), [])
  assert.deepEqual(store.movedThreadEdits({ ...thread, botId: 'other-bot' }, replacement), [])
  assert.deepEqual(track.mock.calls, [], 'discovering a retained edit does not count as opening it')
  const recovery = store.openMovedThreadEdits(thread, replacement)
  assert.ok(recovery)
  assert.deepEqual(track.mock.calls.map(({ arguments: args }) => args), [[{ event: 'moved_thread_edit_opened' }]])
  const selected = failed.find(({ data }) => data.text === draft)!
  assert.deepEqual(selected.data.attachments, [reportAttachment])
  recovery.discard(selected)
  assert.deepEqual(recovery.entries().map(({ data }) => data.text), ['Another edit'])
  assert.ok(!store.threadEntriesOf(threadId).includes(selected))
  assert.ok(store.threadEntriesOf(threadId).some(({ data }) => data.text === 'Not an edit'))
  assert.deepEqual(store.threadEntriesOf(replacement), [])
  assert.equal(store.composerDrafts.get(draftKey), 'replacement draft')
  assert.deepEqual(store.draftFiles.get(draftKey), [reportFile])
  assert.deepEqual(calls.map(({ method }) => method),
    ['recallQueuedForEdit', 'sendToExpectedThread', 'recallQueuedForEdit', 'sendToExpectedThread', 'send'])
})

test('Draft kept recovers an accepted recall after a same-Host task move and reopening Desktop', async (t) => {
  t.mock.method(analytics, 'track', (_event: AnalyticsEvent) => {})
  const text = '  Original text\n\n🙂\n '
  const { previous, open, emit, original, thread, threadId, computer, draftKey, recalls, calls, fileReads } =
    await startThreadEdit(t, { text })
  const replacement = 'replacement-thread'
  const newerText = 'New typing for the replacement'
  const newerFile = { ...reportFile, id: 'replacement-file' }
  const assigned = { id: thread.taskId, thread: replacement, status: 'working', talk: true, talkFiles: true }
  const update = { type: 'bot', bot: { id: thread.botId, rev: 132, work: [
    assigned, { ...assigned, id: 'unrelated-task' },
  ] } }
  emit({ ...original, rev: 131, data: { ...original.data, removed: true, recalled: 1 } })
  previous.send(update)
  previous.closeOriginal()
  previous.store.composerDrafts.set(draftKey, newerText)
  await previous.store.draftFiles.set(draftKey, [newerFile])
  recalls[0]!.reply({ text, attachments: [reportAttachment] })
  await nextTurn()
  assert.equal(previous.store.composerDrafts.get(draftKey), newerText)
  previous.store.retire()

  const reopen = async (host = 'host', authenticatedComputer = computer) => {
    const next = open()
    await next.connect(132, 1, host, authenticatedComputer)
    next.send(update)
    await next.store.draftFiles.ready
    await nextTurn()
    return next
  }
  const { store, send } = await reopen()
  const recovery = store.openMovedThreadEdits(thread, replacement)
  assert.ok(recovery, 'the accepted reply must outlive the store that received it')
  const [entry] = recovery.entries()
  assert.ok(entry)
  assert.equal(entry.data.text, text)
  assert.deepEqual(entry.data.attachments, [reportAttachment])
  assert.equal(recovery.entries().length, 1)
  assert.deepEqual([...store.draftFiles.savedThreadEdits.values()].map(({ recalls }) => recalls), [[
    { ...thread, threadId, computerId: computer, hostId: 'host', entryId: original.id, seq: original.seq },
  ]])
  assert.deepEqual(store.movedThreadEdits(thread, threadId), [])
  assert.deepEqual(store.movedThreadEdits({ ...thread, taskId: 'unrelated-task' }, replacement), [])
  send({ type: 'bot', bot: { id: 'unrelated-bot', rev: 133, work: [assigned] } })
  assert.deepEqual(store.movedThreadEdits({ ...thread, botId: 'unrelated-bot' }, replacement), [])
  assert.deepEqual(store.threadEntriesOf(threadId), [], 'a recall is not a failed send to retry')
  assert.deepEqual(store.threadEntriesOf(replacement), [])
  assert.equal(store.composerDrafts.get(draftKey), newerText)
  assert.deepEqual(store.composerDrafts.threadRecalls(draftKey), [])
  assert.deepEqual(store.draftFiles.get(draftKey), [newerFile])
  assert.deepEqual(calls.map(({ method }) => method), ['recallQueuedForEdit'], 'recovery never sends or recalls again')

  t.mock.method(store.fileDownloads, 'saveBytes', async (_key: string, file: typeof reportAttachment, bytes: Uint8Array) => {
    assert.deepEqual(file, reportAttachment)
    assert.deepEqual(bytes, reportFile.data)
    return 'saved' as const
  })
  const save = recovery.saveFile(entry, reportAttachment.id, new AbortController().signal)
  assert.deepEqual(fileReads[0]?.body, { botId: threadId, uploadId: reportAttachment.id, offset: 0 })
  fileReads[0]!.reply({ data: 'AEH/', size: reportFile.data.length })
  assert.equal(await save, 'saved')
  assert.equal(fileReads.length, 1)

  for (const [host, id] of [['replacement-host', computer], ['host', 'different-computer']]) {
    const differentScope = await reopen(host, id)
    assert.deepEqual(differentScope.store.movedThreadEdits(thread, replacement), [])
    differentScope.store.retire()
  }
  recovery.discard(entry)
  await nextTurn()
  assert.deepEqual(recovery.entries(), [])
  store.retire()
  const again = await reopen()
  assert.deepEqual(again.store.movedThreadEdits(thread, replacement), [], 'discard survives reopening too')
  assert.equal(again.store.composerDrafts.get(draftKey), newerText)
  assert.deepEqual(again.store.draftFiles.get(draftKey), [newerFile])
  assert.deepEqual(calls.map(({ method }) => method), ['recallQueuedForEdit', 'readUpload'])
})

test('Draft kept recovers a parked recall on the original thread after a same-Host restore', async (t) => {
  t.mock.method(analytics, 'track', (_event: AnalyticsEvent) => {})
  const text = '  Original text\n\n🙂\n '
  const { previous, open, emit, original, thread, threadId, computer, draftKey, recalls, calls, fileReads, setThreadHistory } =
    await startThreadEdit(t, { text })
  const replacement = 'replacement-thread'
  emit({ ...original, rev: 131, data: { ...original.data, removed: true, recalled: 1 } })
  previous.send(writableThread(replacement, 132))
  recalls[0]!.reply({ text, attachments: [reportAttachment] })
  await nextTurn()
  previous.store.retire()

  const { store, connect, send, requests } = open()
  await connect(132, 1, 'host', computer)
  send(writableThread(replacement, 132))
  await store.draftFiles.ready
  const moved = store.openMovedThreadEdits(thread, replacement)
  assert.ok(moved, 'the recall was parked and persisted')
  const [parked] = moved.entries()
  assert.ok(parked)
  const draft = 'Unsent typing'
  store.composerDrafts.set(draftKey, draft)

  const epoch = store.syncEpoch
  setThreadHistory([original])
  await connect(129, 0, 'host', computer)
  await nextTurn()
  send({ type: 'hello', hostId: 'host', computerId: computer, rev: 129, catchUp: 1 })
  send(writableThread(threadId, 128))
  assert.deepEqual(requests.slice(-2), [132, 0])
  assert.ok(store.syncEpoch > epoch, 'the earlier same-Host revision was accepted as a restore')
  assert.deepEqual(await store.loadThread(thread.botId, threadId), [original])

  const [entry] = store.movedThreadEdits(thread, threadId)
  assert.ok(entry, 'Draft kept must list the parked recall on the restored original thread')
  assert.equal(entry.data.text, text)
  assert.deepEqual(entry.data.attachments, [reportAttachment])
  const recovery = store.openMovedThreadEdits(thread, threadId)
  assert.ok(recovery)
  assert.deepEqual(recovery.entries(), [entry])
  assert.equal(store.composerDrafts.get(draftKey), draft)
  assert.deepEqual(store.composerDrafts.threadRecalls(draftKey), [])
  assert.deepEqual(store.draftFiles.get(draftKey), [])
  moved.discard(parked)
  await nextTurn()
  assert.deepEqual(recovery.entries(), [entry], 'the old recovery cannot discard the restored draft')

  t.mock.method(store.fileDownloads, 'saveBytes', async (_key: string, file: typeof reportAttachment, bytes: Uint8Array) => {
    assert.deepEqual(file, reportAttachment)
    assert.deepEqual(bytes, reportFile.data)
    return 'saved' as const
  })
  const save = recovery.saveFile(entry, reportAttachment.id, new AbortController().signal)
  assert.deepEqual(fileReads[0]?.body, { botId: threadId, uploadId: reportAttachment.id, offset: 0 })
  fileReads[0]!.reply({ data: 'AEH/', size: reportFile.data.length })
  assert.equal(await save, 'saved')

  recovery.discard(entry)
  await nextTurn()
  assert.deepEqual(recovery.entries(), [])
  assert.deepEqual(store.threadEntriesOf(threadId), [original], 'the restored original stays queued')
  assert.equal(store.composerDrafts.get(draftKey), draft)
  assert.deepEqual(calls.map(({ method }) => method), ['recallQueuedForEdit', 'readUpload'], 'recovery never sends or recalls again')
})

test('Draft kept does not park a recall refused after the task moves', async (t) => {
  const { previous: { store, send }, original, thread, threadId, draftKey, recalls } = await startThreadEdit(t)
  const replacement = 'replacement-thread'
  send(writableThread(replacement, 131))
  store.composerDrafts.set(draftKey, 'New typing')
  recalls[0]!.reply({ refused: 'sent' })
  await nextTurn()
  assert.deepEqual(store.threadEntriesOf(threadId), [original])
  assert.equal(store.composerDrafts.get(draftKey), 'New typing')
  assert.deepEqual(store.composerDrafts.threadRecalls(draftKey), [])
  assert.deepEqual(store.movedThreadEdits(thread, replacement), [])
  assert.equal(store.draftFiles.savedThreadEdits.size, 0)
})

test('a read-only archived replacement saves only the selected edit’s available original files', async (t) => {
  const { previous: { store, connect, send, closeOriginal }, draft, files, uploads, sends, pages, fileReads, computer, thread, threadId, draftKey } = await recalledEdit(t)
  const added = { ...reportFile, id: 'picked-file', name: 'picked.txt' }
  const attached = [...files, added]
  store.draftFiles.set(draftKey, attached)
  const submitted = store.submitThreadDraft(thread, threadId, draftKey, draft, attached)
  await nextTurn()
  uploads[0]!.reply({})
  assert.equal(await submitted, true)
  closeOriginal()
  sends[0]!.reject(new HostError(409, 'thread moved'))
  await nextTurn()

  const replacement = 'archived-replacement'
  const archived = { id: thread.taskId, botId: thread.botId, thread: replacement, status: 'done', endedAt: 100, talk: false }
  const [entry] = store.threadEntriesOf(threadId)
  assert.ok(entry)
  await connect(132, 1, 'host', computer)
  send(writableThread(null, 132))
  store.loadFirstOlderThreads()
  await nextTurn()
  pages[0]!.reply({ threads: [archived], more: false })
  await nextTurn()
  const recovery = store.openMovedThreadEdits(thread, replacement)
  assert.ok(recovery)
  assert.deepEqual(recovery.entries(), [entry])

  const saved: string[] = []
  const nativeWrites: Uint8Array[] = []
  const nativeFiles: typeof window.codync.files = {
    begin: async (file) => { saved.push(file.name); return file.name },
    write: async (_handle, offset, data) => { assert.equal(offset, 0); nativeWrites.push(data) },
    finish: async () => {},
    cancel: async () => {},
  }
  Object.defineProperty(window, 'codync', { configurable: true, value: { files: nativeFiles } })
  t.after(() => Reflect.deleteProperty(window, 'codync'))
  const signal = new AbortController().signal
  assert.equal(await recovery.saveFile(entry, 'other-file', signal), 'unavailable')
  assert.equal(await recovery.saveFile(entry, added.id, signal), 'saved')
  assert.equal(fileReads.length, 0, 'a picked file uses held bytes, not an upload ID guess')
  const readOriginal = () => recovery.saveFile(entry, reportAttachment.id, signal)
  const original = readOriginal()
  assert.deepEqual(fileReads[0]?.body, { botId: threadId, uploadId: reportAttachment.id, offset: 0 })
  fileReads[0]!.reply({ data: 'AEH/', size: 3 })
  assert.equal(await original, 'saved')
  assert.deepEqual(saved, [added.name, reportAttachment.name])
  assert.deepEqual(nativeWrites, [added.data, reportFile.data])

  const missing = readOriginal()
  fileReads[1]!.reject(new HostError(404, 'No such upload'))
  assert.equal(await missing, 'unavailable')
  const interrupted = readOriginal()
  await connect(132, 0, 'host', computer)
  fileReads[2]!.reply({ data: 'AA==', size: 3 })
  assert.equal(await interrupted, 'cancelled')
  assert.equal(fileReads.length, 3, 'no next chunk or alternate scope after reconnect')
  assert.deepEqual(saved, [added.name, reportAttachment.name])
  assert.deepEqual(store.movedThreadEdits(thread, replacement), [], 'a cached archive row does not establish the relationship')
  recovery.discard(entry)
  assert.ok(store.threadEntriesOf(threadId).includes(entry))

  store.loadFirstOlderThreads()
  await nextTurn()
  pages[1]!.reply({ threads: [archived], more: false })
  await nextTurn()
  assert.deepEqual(store.movedThreadEdits(thread, replacement), [entry])
  assert.deepEqual(recovery.entries(), [], 'fresh acceptance does not reactivate actions from the old link')
  const reopened = store.openMovedThreadEdits(thread, replacement)
  assert.ok(reopened)
  const moved = reopened.saveFile(entry, reportAttachment.id, signal)
  send(writableThread('newer-replacement', 133))
  fileReads[3]!.reply({ data: 'AEH/', size: 3 })
  assert.equal(await moved, 'cancelled')
  reopened.discard(entry)
  assert.deepEqual(store.movedThreadEdits(thread, 'newer-replacement'), [entry])
  assert.deepEqual(saved, [added.name, reportAttachment.name])
  for (const [host, id] of [['host', 'different-computer'], ['replacement-host', computer]]) {
    await connect(133, 1, host, id)
    send(writableThread(replacement, 133))
    assert.deepEqual(store.movedThreadEdits(thread, replacement), [])
  }
})

for (const source of ['event', 'send reply']) {
  test(`a recalled tombstone settles the matching pending thread send (${source})`, async (t) => {
    let reply!: DeferredCall<{ entry: Entry }>['reply']
    const { store, connect, send } = storeWithStream(t, async (method) => {
      if (method === 'send') return new Promise<{ entry: Entry }>((resolve) => { reply = resolve })
      return hostHello
    })
    const threadId = 'original'
    await connect(130, 0)
    t.after(store.watchThread(threadId))
    store.sendToThread({ botId: 'a', taskId: 'task' }, threadId, reportText, { nonce: reportNonce })
    await nextTurn()
    assert.equal(store.threadEntriesOf(threadId)[0]?.data.status, 'sending')

    const queued = { ...restoredEntry('saved', 131, reportText, reportNonce), botId: threadId }
    const tombstone = { ...queued, rev: 132, data: { ...queued.data, removed: true, recalled: 1710000000000 } }
    if (source === 'event') send({ type: 'threadEntry', thread: threadId, entry: tombstone })
    reply({ entry: source === 'event' ? queued : tombstone })
    await nextTurn()

    assert.deepEqual(store.threadEntriesOf(threadId).filter((row) => !row.data.removed), [], 'neither the tombstone nor a late send reply leaves a retry row')
  })
}

for (const acknowledgedBy of ['send reply', 'history first']) {
  test(`a restored task recovers an acknowledged thread send after closing the panel (${acknowledgedBy})`, { timeout: 5000 }, async (t) => {
    const uploads: Record<string, unknown>[] = []
    const sends: DeferredCall<{ entry: Entry }>[] = []
    const reads: DeferredCall<{ entries: Entry[] }>[] = []
    const { store, connect, requests, send, update } = storeWithStream(t, async (method, params) => {
      const body = params as Record<string, unknown>
      if (method === 'upload' || method === 'uploadToExpectedThread') uploads.push(body)
      if (method === 'send' || method === 'sendToExpectedThread') return new Promise<{ entry: Entry }>((reply, reject) => sends.push({ body, reply, reject }))
      if (method === 'threadEntries') return new Promise<{ entries: Entry[] }>((reply, reject) => reads.push({ body, reply, reject }))
      return hostHello
    })
    const thread = { botId: 'a', taskId: 'task' }
    const threadId = 'thread'
    await connect(130, 1)
    update('a', 128, 'idle')
    const closePanel = store.watchThread(threadId)
    store.sendToThread(thread, threadId, reportText, { files: [reportFile], nonce: reportNonce })
    await nextTurn()
    const [local] = store.threadEntriesOf(threadId)
    assert.ok(local)
    const entry: Entry = { ...local, id: 'saved', seq: 3, rev: 130, data: { ...local.data, status: 'sent' } }
    if (acknowledgedBy === 'history first') {
      const history = store.loadThread(thread.botId, threadId)
      await nextTurn()
      reads[0]!.reply({ entries: [entry] })
      await history
      assert.deepEqual(store.threadEntriesOf(threadId), [entry])
    }
    sends[0]!.reply({ entry })
    await nextTurn()
    assert.deepEqual(store.threadEntriesOf(threadId), [entry])
    closePanel()

    await connect(129, 0)
    await nextTurn()
    assert.deepEqual(requests, [0, 128, 0])
    send({ type: 'hello', hostId: 'host', rev: 129, catchUp: 1 })
    update('a', 128, 'idle')
    t.after(store.watchThread(threadId))
    const [failed] = store.threadEntriesOf(threadId)
    assert.deepEqual(failed, { ...local, data: { ...local.data, status: 'failed' } })
    assert.equal(sends.length, 1)
    store.resendToThread(thread, failed!)
    await nextTurn()
    assert.equal(uploads.length, 2)
    assert.equal(sends.length, 2)
    const uploadId = uploads[1]?.uploadId
    assert.deepEqual(uploads[1], { ...uploads[0], uploadId })
    assert.deepEqual(sends[1]?.body, { ...sends[0]!.body, attachments: [uploadId] })
  })
}

for (const activity of ['bot update during lookup', 'bot update after lookup', 'matching thread entry'] as const) {
  test(`recovery of a thread send confirmed after reconnect (${activity})`, { timeout: 5000 }, async (t) => {
    const track = t.mock.method(analytics, 'track', () => {})
    const retained = [{ event: 'thread_send_retained_after_cursor' }]
    const tracked = () => track.mock.calls.flatMap(({ arguments: args }) => args)
    const reads: DeferredCall<{ entries: Entry[] }>[] = []
    const writes: { method: string; body: Record<string, unknown> }[] = []
    const sends: DeferredCall<{ entry: Entry }>[] = []
    const { store, connect, drop, requests, send, update } = storeWithStream(t, async (method, params) => {
      const body = params as Record<string, unknown>
      if (method === 'threadEntries') return new Promise<{ entries: Entry[] }>((reply, reject) => reads.push({ body, reply, reject }))
      if (method === 'upload' || method === 'uploadToExpectedThread') writes.push({ method, body })
      if (method === 'send' || method === 'sendToExpectedThread') {
        writes.push({ method, body })
        return new Promise<{ entry: Entry }>((reply, reject) => sends.push({ body, reply, reject }))
      }
      return hostHello
    })
    const thread = { botId: 'a', taskId: 'task' }
    const threadId = 'thread'
    await connect(130, 1)
    update('a', 128, 'idle')
    const closePanel = store.watchThread(threadId)
    store.sendToThread(thread, threadId, reportText, { files: [reportFile], nonce: reportNonce })
    await nextTurn()
    const [local] = store.threadEntriesOf(threadId)
    assert.ok(local)
    const entry: Entry = { ...local, id: 'saved', seq: 3, rev: 131, data: { ...local.data, status: 'sent' } }
    drop()
    sends[0]!.reply({ entry })
    await nextTurn()
    assert.deepEqual(store.threadEntriesOf(threadId), [local])
    assert.equal(reads.length, 0)

    await connect(131, 1)
    assert.equal(reads.length, 0)
    update('a', 130, 'idle')
    await nextTurn()
    assert.deepEqual(reads[0]?.body, { botId: thread.botId, threadId })
    if (activity === 'bot update during lookup') update('unrelated', 133, 'idle')
    reads[0]!.reply({ entries: [entry] })
    await nextTurn()
    assert.deepEqual(store.threadEntriesOf(threadId), [entry])
    assert.deepEqual(writes.map(({ method }) => method), ['upload', 'send'])
    assert.deepEqual(tracked(), activity === 'bot update during lookup' ? retained : [])
    if (activity === 'bot update during lookup') {
      const page = store.loadThread(thread.botId, threadId)
      await nextTurn()
      reads[1]!.reply({ entries: [entry] })
      await page
    }
    closePanel()

    if (activity === 'bot update after lookup') {
      update('unrelated', 132, 'idle')
      send({ type: 'threadEntry', thread: 'other-thread', entry: { ...entry, id: 'other-send', botId: 'other-thread', rev: 133 } })
    } else if (activity === 'matching thread entry') {
      send({ type: 'threadEntry', thread: threadId, entry: { ...entry, rev: 132 } })
      update('unrelated', 133, 'idle')
    }
    assert.deepEqual(tracked(), activity === 'matching thread entry' ? [] : retained)

    await connect(129, 0)
    await nextTurn()
    assert.deepEqual(requests, [0, 128, 133, 0])
    send({ type: 'hello', hostId: 'host', rev: 129, catchUp: 1 })
    update('a', 128, 'idle')
    t.after(store.watchThread(threadId))
    if (activity === 'matching thread entry') {
      assert.deepEqual(store.threadEntriesOf(threadId), [], 'a streamed send is not restored as a draft')
      return
    }
    const [recovered] = store.threadEntriesOf(threadId)
    assert.deepEqual(recovered, { ...local, data: { ...local.data, status: 'failed' } })

    store.resendToThread(thread, recovered!)
    await nextTurn()
    assert.deepEqual(writes.map(({ method }) => method), ['upload', 'send', 'uploadToExpectedThread', 'sendToExpectedThread'])
    const uploadId = writes[2]?.body.uploadId
    assert.deepEqual(writes[2]?.body, { ...writes[0]!.body, uploadId })
    assert.deepEqual(writes[3]?.body, { ...sends[0]!.body, attachments: [uploadId] })
  })
}

test('a second zero-cursor fetch discards the first partial replay', { timeout: 5000 }, async (t) => {
  const { store, send, connect, update, requests, nextStream, drop } = storeWithStream(t)
  await connect(130, 1)
  update('a', 128, 'idle')
  await connect(26, 0)
  await nextTurn()
  send({ type: 'hello', hostId: 'host', rev: 26, catchUp: 2 })
  send({ type: 'entry', entry: restoredEntry('shared', 25, 'Partial copy') })
  const retried = nextStream()
  drop()
  await retried
  send({ type: 'hello', hostId: 'host', rev: 24, catchUp: 2 })
  send({ type: 'entry', entry: restoredEntry('shared', 21, 'Restored copy') })
  update('a', 22, 'idle')
  assert.deepEqual(requests, [0, 128, 0, 0])
  assert.equal(store.allEntries('a')[0]?.data.text, 'Restored copy')
})

for (const counted of [true, false]) {
  test(`an interrupted ${counted ? 'counted' : 'legacy'} recovery deletion keeps the draft and retry`, { timeout: 5000 }, async (t) => {
    const uploads: string[] = []
    const sends: string[] = []
    const { store, send, connect, update, requests, nextStream, drop } = storeWithStream(t, async (method, body) => {
      if (method === 'upload') uploads.push((body as { data: string }).data)
      if (method === 'send') {
        sends.push((body as { clientNonce: string }).clientNonce)
        return new Promise(() => {})
      }
      return hostHello
    })
    await connect(130, 1)
    update('a', 128, 'idle')
    store.selection = 'a'
    const file = { id: 'file', name: 'report.txt', data: Uint8Array.of(65) }
    store.composerDrafts.set('a', 'Unsent draft')
    store.draftFiles.set('a', [file])
    store.send('Retry me', 'a', { nonce: 'pending', files: [file] })
    await nextTurn()

    await connect(26, 0)
    await nextTurn()
    send({ type: 'hello', hostId: 'host', rev: 26, catchUp: counted ? 2 : undefined })
    send({ type: 'bot', bot: { id: 'a', rev: 25, deleted: true } })
    assert.equal(store.bots.has('a'), false)
    const retried = nextStream()
    drop()
    await retried
    send({ type: 'hello', hostId: 'host', rev: 24, catchUp: counted ? 1 : undefined })
    update('a', 22, 'idle')
    if (!counted) update('a', 27, 'idle')
    assert.deepEqual(requests, [0, 128, 0, 0])
    assert.deepEqual([store.composerDrafts.get('a'), store.draftFiles.get('a'), store.selection], ['Unsent draft', [file], 'a'])
    const pending = store.allEntries('a')[0]!
    assert.equal(pending.data.status, 'failed')
    store.retry(pending)
    await nextTurn()
    assert.deepEqual(uploads, ['QQ==', 'QQ=='])
    assert.deepEqual(sends, ['pending', 'pending'])

    await connect(30, 0)
    send({ type: 'bot', bot: { id: 'a', rev: 31, deleted: true } })
    assert.equal(store.composerDrafts.get('a'), '')
    assert.deepEqual(store.draftFiles.get('a'), [])
    assert.equal(store.selection, null)
    store.retry(pending)
    await nextTurn()
    assert.deepEqual(uploads, ['QQ==', 'QQ=='], 'a removed retry no longer has its upload bytes')
    assert.deepEqual(store.allEntries('a'), [])
  })

  test(`a complete ${counted ? 'counted' : 'legacy'} recovery clears only bots still deleted`, async (t) => {
    const { store, send, connect, update } = storeWithStream(t, async (method) => method === 'send' ? new Promise(() => {}) : hostHello)
    await connect(130, 2)
    update('a', 127, 'idle')
    update('b', 128, 'idle')
    const file = { id: 'file', name: 'report.txt', data: Uint8Array.of(65) }
    for (const id of ['a', 'b']) {
      store.composerDrafts.set(id, `Draft ${id}`)
      store.draftFiles.set(id, [file])
      store.sidePanels.set(`${id}/thread/t`, { open: true })
      store.send(`Pending ${id}`, id, { nonce: id })
    }
    await connect(26, 0)
    await nextTurn()
    send({ type: 'hello', hostId: 'host', rev: 26, catchUp: counted ? 5 : undefined })
    send({ type: 'bot', bot: { id: 'a', rev: 21, deleted: true } })
    send({ type: 'bot', bot: { id: 'b', rev: 22, deleted: true } })
    send({ type: 'bot', bot: { id: 'a', rev: 20, status: 'idle' } })
    update('b', 23, 'idle')
    assert.equal(store.composerDrafts.get('a'), 'Draft a', 'the snapshot is still incomplete')
    assert.equal(store.sidePanels.get('a/thread/t').open, true, 'the incomplete snapshot cannot discard the panel')
    assert.equal(store.bots.has('a'), false, 'a stale bot row cannot supersede the deletion')
    update('b', counted ? 24 : 27, 'idle')
    assert.equal(store.composerDrafts.get('a'), '')
    assert.deepEqual(store.draftFiles.get('a'), [])
    assert.deepEqual(store.allEntries('a'), [])
    assert.equal(store.sidePanels.get('a/thread/t').open, false)
    assert.equal(store.sidePanels.get('b/thread/t').open, true)
    assert.equal(store.composerDrafts.get('b'), 'Draft b')
    assert.deepEqual(store.draftFiles.get('b'), [file])
    assert.equal(store.allEntries('b')[0]?.data.clientNonce, 'b')
  })
}

for (const counted of [true, false]) {
  test(`a receipt in an interrupted ${counted ? 'counted' : 'legacy'} recovery leaves the text and files retryable`, { timeout: 5000 }, async (t) => {
    const uploads: Record<string, unknown>[] = []
    const sends: { body: Record<string, unknown>; reply: (answer: unknown) => void }[] = []
    const { store, send, connect, update, requests, nextStream, drop } = storeWithStream(t, async (method, body) => {
      const params = body as Record<string, unknown>
      if (method === 'upload') uploads.push(params)
      if (method === 'send') return new Promise((reply) => sends.push({ body: params, reply }))
      return hostHello
    })
    await connect(130, 1)
    update('a', 128, 'idle')
    store.send('Retry me', 'a', { nonce: 'pending', files: [{ id: 'file', name: 'report.txt', data: Uint8Array.of(65) }] })
    await nextTurn()

    await connect(26, 0)
    await nextTurn()
    send({ type: 'hello', hostId: 'host', rev: 26, catchUp: counted ? 3 : undefined })
    update('a', 21, 'idle')
    send({ type: 'entry', entry: restoredEntry('partial', 23, 'Retry me', 'pending') })
    const retried = nextStream()
    drop()
    await retried
    send({ type: 'hello', hostId: 'host', rev: 24, catchUp: counted ? 1 : undefined })
    update('a', 22, 'idle')
    assert.deepEqual(requests, [0, 128, 0, 0])
    assert.deepEqual(store.allEntries('a').map((e) => [e.id, e.data.text, e.data.status]), [['local-pending', 'Retry me', 'failed']])

    store.retry(store.allEntries('a')[0]!)
    await nextTurn()
    assert.deepEqual(uploads.map((u) => [u.botId, u.name, u.data]), Array(2).fill(['a', 'report.txt', 'QQ==']))
    assert.deepEqual(sends.map((s) => [s.body.botId, s.body.text, s.body.clientNonce]), Array(2).fill(['a', 'Retry me', 'pending']))
    assert.deepEqual(sends[1]?.body.attachments, [uploads[1]?.uploadId])
    sends[1]!.reply({ entry: restoredEntry('saved', 25, 'Retry me', 'pending') })
    await nextTurn()
    assert.deepEqual(store.allEntries('a').map((e) => e.id), ['saved'], 'an RPC confirms even during recovery')
  })

  test(`a complete ${counted ? 'counted' : 'legacy'} recovery confirms a restored send once`, async (t) => {
    const { store, send, connect, update } = storeWithStream(t, async (method) => method === 'send' ? new Promise(() => {}) : hostHello)
    await connect(130, 1)
    update('a', 128, 'idle')
    store.send('Already saved', 'a', { nonce: 'pending' })
    await connect(26, 0)
    await nextTurn()

    send({ type: 'hello', hostId: 'host', rev: 26, catchUp: counted ? 3 : undefined })
    update('a', 21, 'idle')
    const entry = restoredEntry('saved', 23, 'Already saved', 'pending')
    send({ type: 'entry', entry })
    assert.ok(store.allEntries('a').some((e) => e.id === 'local-pending'))
    update('a', counted ? 24 : 27, 'idle')
    assert.deepEqual(store.allEntries('a').map((e) => e.id), ['saved'])
    send({ type: 'entry', entry })
    assert.deepEqual(store.allEntries('a').map((e) => e.id), ['saved'])
  })
}

test('a late send success before a restore hello leaves the original report retryable', { timeout: 5000 }, async (t) => {
  const { store, startSend, disconnect, reopen, send, update, nextStream, requests, uploads, sends, confirmedCount } = storeWithDeferredSend(t)
  const { local, entry, reply } = await startSend()
  await disconnect()
  reply({ entry })
  await nextTurn()
  assert.equal(store.shownConnection.kind, 'online')
  assert.deepEqual(requests, [0])

  await reopen()
  const replay = nextStream()
  send({ type: 'hello', hostId: 'host', rev: 26, catchUp: 0 })
  await replay
  assert.deepEqual(requests, [0, 128, 0])
  send({ type: 'hello', hostId: 'host', rev: 26, catchUp: 2 })
  update('a', 21, 'idle')
  const history = restoredEntry('old-history', 24, 'Earlier message')
  send({ type: 'entry', entry: history })
  t.mock.timers.tick(1000)
  await nextTurn()

  assert.equal(uploads.length, 1, 'recovery does not upload again')
  assert.equal(sends.length, 1, 'recovery does not resend')
  const restored = store.allEntries('a')
  assert.equal(restored[0]?.id, history.id)
  const pending = restored.filter((e) => e.kind === 'user')
  assert.deepEqual(pending.map(({ id, data }) => ({ id, data })), [
    { id: local.id, data: { ...local.data, status: 'failed' } },
  ], 'the restored chat offers manual retry for the original text and attachment')
  assert.equal(confirmedCount(), 0, 'the abandoned attempt never counts as delivered')

  store.retry(pending[0]!)
  await nextTurn()
  assert.equal(uploads.length, 2)
  assert.equal(sends.length, 2)
  const uploadId = uploads[1]?.uploadId
  assert.ok(typeof uploadId === 'string' && uploadId)
  assert.deepEqual(uploads[1], { ...uploads[0], uploadId }, 'retry uploads the same filename and bytes')
  assert.deepEqual(sends[1]?.body, { ...sends[0]!.body, attachments: [uploadId] }, 'retry keeps the text and nonce and references its upload')

  const confirmed = { ...restoredEntry('retried-report', 27, reportText, reportNonce), seq: 2 }
  confirmed.data.attachments = [{ ...reportAttachment, id: uploadId }]
  sends[1]!.reply({ entry: confirmed })
  await nextTurn()
  assert.deepEqual(store.allEntries('a').map((e) => e.id), [history.id, confirmed.id])
  assert.equal(confirmedCount(), 1)
})

test('a reused revision cannot confirm an absent send or clear its files', { timeout: 5000 }, async (t) => {
  const { historyCalls, reportLookup, assertRetryable } = await storeAfterReusedSendRevision(t)
  historyCalls[0]?.reply({ entries: [] })
  await nextTurn()
  await assertRetryable()
  reportLookup()
})

for (const mismatch of ['id', 'nonce'] as const) {
  test(`a history row at the same sequence with a different ${mismatch} leaves the send retryable`, { timeout: 5000 }, async (t) => {
    const { entry, historyCalls, reportLookup, assertRetryable } = await storeAfterReusedSendRevision(t)
    const other = mismatch === 'id'
      ? { ...entry, id: 'other-report' }
      : { ...entry, data: { ...entry.data, clientNonce: 'other-nonce' } }
    historyCalls[0]?.reply({ entries: [other] })
    await nextTurn()
    await assertRetryable()
    reportLookup()
  })
}

test('a failed history request leaves the late send and files retryable', { timeout: 5000 }, async (t) => {
  const { historyCalls, reportLookup, assertRetryable } = await storeAfterReusedSendRevision(t)
  historyCalls[0]?.reject(new HostError(500, 'History unavailable'))
  await nextTurn()
  await assertRetryable()
  reportLookup()
})

test('a late send with an unsafe history bound stays retryable', { timeout: 5000 }, async (t) => {
  const { historyCalls, assertRetryable } = await storeAfterReusedSendRevision(t, Number.MAX_SAFE_INTEGER)
  assert.equal(historyCalls.length, 0, 'seq + 1 must be a safe integer before reading history')
  await assertRetryable()
})

test('matching current history confirms a late send once without an echo', { timeout: 5000 }, async (t) => {
  const { store, entry, local, reportLookup, uploads, sends, confirmedCount } = await storeAfterReusedSendRevision(t)
  const lookup = reportLookup()
  assert.deepEqual(store.allEntries('a'), [local], 'the report is still local while history is in flight')
  assert.equal(confirmedCount(), 0)

  const saved = { ...entry, rev: 130, updatedAt: 130, data: { ...entry.data, status: 'sent' } }
  lookup.reply({ entries: [saved] })
  await nextTurn()
  assert.deepEqual(store.allEntries('a'), [saved])
  assert.equal(confirmedCount(), 1)

  store.retry(local)
  await nextTurn()
  assert.equal(uploads.length, 1, 'the old local row no longer has upload bytes')
  assert.equal(sends.length, 1)
  assert.deepEqual(store.allEntries('a'), [saved])
  assert.equal(confirmedCount(), 1)
})

for (const echoFirst of [true, false]) {
  test(`a late send confirms once with ${echoFirst ? 'echo before history' : 'history before echo'}`, { timeout: 5000 }, async (t) => {
    const { store, entry, reportLookup, send, confirmedCount } = await storeAfterReusedSendRevision(t)
    const lookup = reportLookup()
    const echoed = { ...entry, rev: 130, updatedAt: 130, data: { ...entry.data, status: 'sent' } }

    if (echoFirst) {
      send({ type: 'entry', entry: echoed })
      assert.deepEqual(store.allEntries('a'), [echoed])
      assert.equal(confirmedCount(), 1)
      lookup.reply({ entries: [entry] })
    } else {
      lookup.reply({ entries: [entry] })
      await nextTurn()
      assert.deepEqual(store.allEntries('a'), [entry])
      assert.equal(confirmedCount(), 1)
      send({ type: 'entry', entry: echoed })
    }
    await nextTurn()
    assert.deepEqual(store.allEntries('a'), [echoed])
    assert.equal(confirmedCount(), 1)
  })
}

for (const [reconnects, when] of [
  [0, 'while the stream is down'],
  [1, 'after one same-host reconnect'],
  [2, 'after two same-host reconnects'],
] as const) {
  test(`history from a closed stream is ignored ${when}`, { timeout: 5000 }, async (t) => {
    const { store, local, entry, reportLookup, historyCalls, drop, nextStream, send, requests, confirmedCount } = await storeAfterReusedSendRevision(t)
    const lookup = reportLookup()
    drop()
    await nextTurn()
    for (let i = 0; i < reconnects; i++) {
      const opened = nextStream()
      t.mock.timers.tick(1000)
      await opened
      send({ type: 'hello', hostId: 'host', rev: entry.rev, catchUp: 0 })
      if (i + 1 < reconnects) {
        drop()
        await nextTurn()
      }
    }
    assert.deepEqual(requests, [0, 128, ...Array<number>(reconnects).fill(entry.rev)])
    assert.deepEqual(store.allEntries('a').map(reportDetails), [reportDetails(local)])

    lookup.reply({ entries: [entry] })
    await nextTurn()
    assert.deepEqual(store.allEntries('a').map(reportDetails), [reportDetails(local)])
    assert.equal(confirmedCount(), 0)

    if (reconnects) {
      assert.deepEqual(historyCalls.map(({ body }) => body), Array(reconnects + 1).fill(lookup.body))
      const saved = { ...entry, rev: 130, updatedAt: 130, data: { ...entry.data, status: 'sent' } }
      historyCalls.at(-1)!.reply({ entries: [saved] })
      await nextTurn()
      assert.deepEqual(store.allEntries('a'), [saved])
      assert.equal(confirmedCount(), 1)
      for (const prior of historyCalls.slice(1, -1)) prior.reply({ entries: [entry] })
      await nextTurn()
      assert.deepEqual(store.allEntries('a'), [saved])
      assert.equal(confirmedCount(), 1)
    }
  })
}

for (const restored of [true, false]) {
  test(`a late history match is ignored ${restored ? 'after a rewind' : 'after a host change'}`, { timeout: 5000 }, async (t) => {
    const { entry, reportLookup, connect, send, update, requests, assertRetryable } = await storeAfterReusedSendRevision(t)
    t.after(() => storage.clear())
    const lookup = reportLookup()
    if (restored) {
      await connect(128, 0)
      await nextTurn()
      send({ type: 'hello', hostId: 'host', rev: 128, catchUp: 1 })
      update('a', 128, 'idle')
      assert.deepEqual(requests, [0, 128, entry.rev, 0])
    } else {
      await connect(entry.rev, 1, 'replacement-host')
      update('a', entry.rev, 'idle')
      assert.deepEqual(requests, [0, 128, entry.rev])
    }

    lookup.reply({ entries: [entry] })
    await nextTurn()
    await assertRetryable()
  })
}

test('a history match cannot put back a send discarded during the lookup', { timeout: 5000 }, async (t) => {
  const { store, local, entry, reportLookup, confirmedCount } = await storeAfterReusedSendRevision(t)
  const lookup = reportLookup()
  store.discard(local)
  assert.deepEqual(store.allEntries('a'), [])

  lookup.reply({ entries: [entry] })
  await nextTurn()
  assert.deepEqual(store.allEntries('a'), [])
  assert.equal(confirmedCount(), 0)
})

test('an old history match leaves a new same-nonce send and its files alone', { timeout: 5000 }, async (t) => {
  const { store, entry, reportLookup, uploads, sends, confirmedCount } = await storeAfterReusedSendRevision(t)
  const lookup = reportLookup()
  const text = 'Send the updated report'
  const file = { id: 'local-updated-report', name: 'updated-report.txt', data: Uint8Array.of(66) }
  store.send(text, 'a', { nonce: reportNonce, files: [file] })
  await nextTurn()
  const [resending] = store.allEntries('a')
  assert.equal(resending?.data.text, text)
  assert.equal(sends.length, 2)

  lookup.reply({ entries: [entry] })
  await nextTurn()
  assert.deepEqual(store.allEntries('a'), [resending])
  assert.equal(confirmedCount(), 0)

  sends[1]!.reject(new HostError(400, 'Send declined'))
  await nextTurn()
  const [failed] = store.allEntries('a')
  assert.equal(failed?.data.status, 'failed')
  store.retry(failed!)
  await nextTurn()
  assert.deepEqual(uploads.slice(1).map(({ name, data }) => [name, data]), Array(2).fill([file.name, 'Qg==']))
  assert.deepEqual(sends[2]?.body, { ...sends[1]!.body, attachments: [uploads[2]?.uploadId] })
})

test('a same-host hello at the stream cursor leaves a newer send pending until its echo', { timeout: 5000 }, async (t) => {
  const { store, startSend, disconnect, reopen, send, requests, uploads, sends, confirmedCount } = storeWithDeferredSend(t)
  const { local, entry, reply } = await startSend()
  await disconnect()
  reply({ entry })
  await nextTurn()
  await reopen()

  const helloRev = 128
  assert.ok(helloRev < entry.rev)
  send({ type: 'hello', hostId: 'host', rev: helloRev, catchUp: 0 })
  await nextTurn()
  assert.deepEqual(requests, [0, helloRev], 'a hello at the requested cursor makes no zero-cursor replay')
  assert.equal(uploads.length, 1)
  assert.equal(sends.length, 1)
  assert.deepEqual({ messages: store.allEntries('a').map(reportDetails), confirmed: confirmedCount() }, {
    messages: [reportDetails(local)], confirmed: 0,
  }, 'the hello has not reached the late RPC revision')

  send({ type: 'entry', entry })
  await nextTurn()
  assert.deepEqual(store.allEntries('a'), [entry])
  assert.equal(confirmedCount(), 1)
  assert.equal(uploads.length, 1)
  assert.equal(sends.length, 1)
})

test('an interrupted reconnect leaves a late send pending until the next catch-up completes', { timeout: 5000 }, async (t) => {
  const { store, startSend, disconnect, reopen, send, drop, nextStream, requests, uploads, sends, confirmedCount } = storeWithDeferredSend(t)
  const { local, entry, reply } = await startSend()
  await disconnect()
  await reopen()
  send({ type: 'hello', hostId: 'host', rev: 130, catchUp: 2 })
  reply({ entry })
  await nextTurn()
  assert.deepEqual(store.allEntries('a'), [local])
  assert.equal(confirmedCount(), 0)
  send({ type: 'icons' })

  const reopened = nextStream()
  drop()
  await nextTurn()
  t.mock.timers.tick(1000)
  await reopened
  assert.deepEqual(requests, [0, 128, 128])
  send({ type: 'hello', hostId: 'host', rev: 130, catchUp: 1 })
  assert.deepEqual(store.allEntries('a'), [local])
  send({ type: 'entry', entry })
  assert.deepEqual(store.allEntries('a'), [entry])
  assert.equal(confirmedCount(), 1)
  assert.equal(uploads.length, 1)
  assert.equal(sends.length, 1)
})

for (const counted of [true, false]) {
  const protocol = counted ? 'counted' : 'legacy'

  test(`an interrupted ordinary ${protocol} replay leaves the report retryable after restore`, { timeout: 5000 }, async (t) => {
    const fixture = await storeDuringSendReplay(t, counted)
    const { store, local, reconnect, nextStream, send, update, requests, historyCalls, confirmedCount } = fixture
    const partial = { rows: store.allEntries('a'), confirmed: confirmedCount() }
    await reconnect()
    const replay = nextStream()
    send({ type: 'hello', hostId: 'host', rev: 128, catchUp: counted ? 0 : undefined })
    await replay
    send({ type: 'hello', hostId: 'host', rev: 128, catchUp: counted ? 1 : undefined })
    update('a', 128, 'idle')
    if (!counted) update('unrelated', 129, 'idle')

    assert.deepEqual(requests, [0, 128, 129, 0])
    assert.equal(historyCalls.length, 0, 'a rewind abandons the old transcript evidence')
    await assertReportRetryable(fixture, local)
    assert.deepEqual(partial, { rows: [local], confirmed: 0 })
  })

  test(`a healthy ${protocol} reconnect verifies a send passed by the replay cursor`, { timeout: 5000 }, async (t) => {
    const fixture = await storeDuringSendReplay(t, counted)
    const { store, local, entry, reply, reconnect, send, update, historyCalls, uploads, sends, confirmedCount } = fixture
    await reconnect()
    send({ type: 'hello', hostId: 'host', rev: 130, catchUp: counted ? 1 : undefined })
    if (!counted) update('unrelated', 130, 'idle')
    assert.equal(historyCalls.length, 0, 'this stream has yet to finish replay')

    update('unrelated', counted ? 130 : 131, 'idle')
    await nextTurn()
    const lookup = lookupReport(fixture, entry)
    assert.deepEqual(store.allEntries('a'), [local])
    assert.equal(confirmedCount(), 0)
    const saved = { ...entry, rev: 130, updatedAt: 130, data: { ...entry.data, status: 'sent' } }
    lookup.reply({ entries: [saved] })
    await nextTurn()
    assert.deepEqual(store.allEntries('a'), [saved])
    assert.equal(confirmedCount(), 1)

    reply({ entry })
    send({ type: 'entry', entry })
    await nextTurn()
    assert.deepEqual(store.allEntries('a'), [saved])
    assert.equal(confirmedCount(), 1)
    assert.equal(uploads.length, 1)
    assert.equal(sends.length, 1)
  })

  test(`an ordinary ${protocol} replay confirms a report once at completion`, { timeout: 5000 }, async (t) => {
    const { store, local, entry, send, update, historyCalls, confirmedCount } = await storeDuringSendReplay(t, counted)
    assert.deepEqual(store.allEntries('a'), [local], 'the matching entry arrived during incomplete replay')
    assert.equal(confirmedCount(), 0)

    update('unrelated', counted ? 130 : 131, 'idle')
    assert.deepEqual(store.allEntries('a'), [entry])
    assert.equal(confirmedCount(), 1)
    assert.equal(historyCalls.length, 0, 'the completed stream already proved the entry')
    send({ type: 'entry', entry })
    assert.deepEqual(store.allEntries('a'), [entry])
    assert.equal(confirmedCount(), 1)
  })
}

test('a local reaction during replay does not prevent the report from being confirmed', { timeout: 5000 }, async (t) => {
  const { store, local, entry, update, confirmedCount, historyCalls } = await storeDuringSendReplay(t, true)
  store.react(local, '👍')
  assert.deepEqual(store.allEntries('a'), [{ ...local, data: { ...local.data, reactions: ['👍'] } }])
  await nextTurn()

  update('unrelated', 130, 'idle')
  assert.deepEqual(store.allEntries('a'), [entry])
  assert.equal(confirmedCount(), 1)
  assert.equal(historyCalls.length, 0)
})

test('a buffered entry leaves a replacement same-nonce send pending when replay completes', { timeout: 5000 }, async (t) => {
  const { store, entry, update, sends, confirmedCount, historyCalls } = await storeDuringSendReplay(t, true)
  const text = 'Send the updated report'
  store.send(text, 'a', { nonce: reportNonce, files: [reportFile] })
  await nextTurn()
  const [replacement] = store.allEntries('a')
  assert.equal(replacement?.data.text, text)
  assert.equal(sends.length, 2)

  update('unrelated', 130, 'idle')
  assert.deepEqual(store.allEntries('a'), [entry, replacement])
  assert.equal(confirmedCount(), 0)
  assert.equal(historyCalls.length, 0)

  sends[1]!.reply({ entry })
  await nextTurn()
  assert.deepEqual(store.allEntries('a'), [entry])
  assert.equal(confirmedCount(), 1)
})

test('discarding a local send drops its held RPC receipt', { timeout: 5000 }, async (t) => {
  const { store, startSend, disconnect, reopen, send, confirmedCount } = storeWithDeferredSend(t)
  const { local, entry, reply } = await startSend()
  await disconnect()
  reply({ entry })
  await nextTurn()
  assert.deepEqual(store.allEntries('a'), [local])
  store.discard(local)

  await reopen()
  send({ type: 'hello', hostId: 'host', rev: 130, catchUp: 0 })
  assert.deepEqual(store.allEntries('a'), [])
  assert.equal(confirmedCount(), 0)
})

test('retiring during reconnect prevents a held RPC receipt from being applied', { timeout: 5000 }, async (t) => {
  const { store, startSend, disconnect, reopen, send, confirmedCount } = storeWithDeferredSend(t)
  const { local, entry, reply } = await startSend()
  await disconnect()
  reply({ entry })
  await nextTurn()
  await reopen()
  store.retire()

  send({ type: 'hello', hostId: 'host', rev: 130, catchUp: 0 })
  assert.deepEqual(store.allEntries('a'), [local])
  assert.equal(confirmedCount(), 0)
})

test('a transient send failure does not replay on a closed stream before restore', { timeout: 5000 }, async (t) => {
  const { store, startSend, drop, nextStream, send, update, requests, uploads, sends } = storeWithDeferredSend(t)
  const { local } = await startSend()
  drop()
  sends[0]!.reject(new HostError(0, 'Send connection closed'))
  await nextTurn()
  t.mock.timers.tick(500)
  await nextTurn()
  assert.equal(store.shownConnection.kind, 'online')
  assert.deepEqual(requests, [0])
  assert.equal(uploads.length, 1)
  assert.equal(sends.length, 1)

  const reopened = nextStream()
  t.mock.timers.tick(500)
  await reopened
  const replay = nextStream()
  send({ type: 'hello', hostId: 'host', rev: 26, catchUp: 0 })
  await replay
  send({ type: 'hello', hostId: 'host', rev: 26, catchUp: 1 })
  update('a', 21, 'idle')
  t.mock.timers.tick(1000)
  await nextTurn()
  assert.deepEqual(requests, [0, 128, 0])
  assert.deepEqual(store.allEntries('a'), [{ ...local, data: { ...local.data, status: 'failed' } }])
  assert.equal(uploads.length, 1)
  assert.equal(sends.length, 1)
})

interface UploadRequest {
  botId?: string
  taskId?: string
  expectedThreadId?: string
  uploadId: string
  name: string
  data: string
  offset: number
  done: boolean
}

const uploadChunkBytes = 384 * 1024
const largeReportFile: OutgoingFile = {
  id: 'local-large-report', name: 'large-report.bin',
  data: Uint8Array.from({ length: uploadChunkBytes + 3 }, (_, i) => i % 251),
}

const retryNeedsUpdate = 'Update Codync on that computer.'

for (const roster of ['matching', 'changed', 'catching up'] as const) {
  test(`a thread retry after failing before readiness stays guarded with a ${roster} roster`, { timeout: 5000 }, async (t) => {
    const calls: { method: string; body: Record<string, unknown> }[] = []
    const thread = { botId: 'a', taskId: 'task' }
    const threadId = 'original'
    let supportsRetry = false
    const { store, connect, send } = storeWithStream(t, async (method, params) => {
      if (!/^(send|upload)(ToExpectedThread)?$/.test(method)) return hostHello
      const body = params as Record<string, unknown>
      calls.push({ method, body })
      if (!method.endsWith('ToExpectedThread')) throw new Error('Unexpected ordinary thread write')
      if (!supportsRetry) throw new HostError(404, 'unknown method')
      if (method === 'uploadToExpectedThread') return {}
      return { entry: { ...restoredEntry('sent', 129, String(body.text), String(body.clientNonce)), botId: threadId } }
    })
    t.after(store.watchThread(threadId))
    store.connection = { kind: 'unpaired' }
    store.sendToThread(thread, threadId, reportText, { files: [reportFile], nonce: reportNonce })
    await nextTurn()
    const failed = store.threadEntriesOf(threadId)[0]!
    assert.equal(failed.data.status, 'failed')
    assert.equal(calls.length, 0)

    await connect(128, roster === 'catching up' ? 2 : 1)
    send({ type: 'bot', rev: 128, bot: {
      id: thread.botId, rev: 128, status: 'idle',
      work: [{ id: thread.taskId, status: 'done', thread: roster === 'changed' ? 'replacement' : threadId, talk: true }],
    } })
    store.reportWorkflowFailure(new HostError(404, 'unknown method'))
    store.resendToThread(thread, failed)
    await nextTurn()
    assert.deepEqual(calls.map(({ method }) => method), ['uploadToExpectedThread'])
    assert.equal(calls[0]!.body.expectedThreadId, threadId)
    assert.equal(store.lastError, retryNeedsUpdate)
    assert.equal(store.quietError, false)
    assert.deepEqual(store.threadEntriesOf(threadId), [failed])

    if (roster === 'matching') {
      supportsRetry = true
      store.resendToThread(thread, failed)
      await nextTurn()
      assert.deepEqual(calls.map(({ method }) => method), ['uploadToExpectedThread', 'uploadToExpectedThread', 'sendToExpectedThread'])
      const upload = calls[1]!.body
      assert.equal(upload.name, reportFile.name)
      assert.deepEqual([...Buffer.from(String(upload.data), 'base64')], [...reportFile.data])
      assert.deepEqual(calls[2]!.body, {
        ...thread, expectedThreadId: threadId, text: reportText, clientNonce: reportNonce, attachments: [upload.uploadId],
      })
      assert.equal(store.threadEntriesOf(threadId)[0]?.id, 'sent')
    }
  })
}

for (const files of [[], [largeReportFile]]) {
  test(`an older host refuses an unconfirmed thread retry ${files.length ? 'with files' : 'without files'}`, async (t) => {
    t.mock.timers.enable({ apis: ['setTimeout'] })
    const calls: { method: string; body: Record<string, unknown> }[] = []
    let supportsRetry = false
    const thread = { botId: 'a', taskId: 'task' }
    const { store, connect, send } = storeWithStream(t, async (method, params) => {
      const body = params as Record<string, unknown>
      if (!/^(send|upload)(ToExpectedThread)?$/.test(method)) return hostHello
      calls.push({ method, body })
      if (method.endsWith('ToExpectedThread') && !supportsRetry) throw new HostError(404, 'unknown method')
      if (method.startsWith('upload')) return {}
      if (calls.filter(({ method }) => method === 'send').length === 1 && method === 'send') throw HostError.unreachable()
      const entry = restoredEntry('sent', 129, String(body.text), String(body.clientNonce))
      return { entry: { ...entry, botId: String(body.expectedThreadId) } }
    })
    await connect(128, 1)
    send({ type: 'bot', rev: 128, bot: { id: 'a', rev: 128, status: 'idle', work: [{ id: 'task', status: 'done', thread: 'original', talk: true }] } })
    t.after(store.watchThread('original'))
    store.sendToThread(thread, 'original', reportText, { files, nonce: reportNonce })
    await nextTurn()
    const ordinary = files.length ? ['upload', 'upload', 'send'] : ['send']
    assert.deepEqual(calls.map(({ method }) => method), ordinary)
    t.mock.timers.tick(500)
    await nextTurn()
    const strict = files.length ? 'uploadToExpectedThread' : 'sendToExpectedThread'
    assert.deepEqual(calls.map(({ method }) => method), [...ordinary, strict])

    const failed = store.threadEntriesOf('original')[0]!
    assert.equal(store.lastError, retryNeedsUpdate)
    assert.equal(failed.data.status, 'failed')
    assert.equal(failed.data.clientNonce, reportNonce)
    assert.equal(failed.data.text, reportText)
    assert.deepEqual(failed.data.attachments?.map(({ name }) => name) ?? [], files.map(({ name }) => name))

    store.resendToThread(thread, failed)
    await nextTurn()
    assert.deepEqual(calls.map(({ method }) => method), [...ordinary, strict, strict])
    assert.equal(store.threadEntriesOf('original')[0]?.data.status, 'failed')

    supportsRetry = true
    store.resendToThread(thread, store.threadEntriesOf('original')[0]!)
    await nextTurn()
    const retry = calls.slice(ordinary.length + 2)
    assert.deepEqual(retry.map(({ method }) => method), files.length
      ? ['uploadToExpectedThread', 'uploadToExpectedThread', 'sendToExpectedThread'] : ['sendToExpectedThread'])
    assert.ok(retry.every(({ body }) => body.expectedThreadId === 'original' && body.taskId === thread.taskId))
    assert.equal(retry.at(-1)?.body.clientNonce, reportNonce)
    if (files.length) {
      assert.deepEqual(retry.slice(0, 2).map(({ body }) => [body.offset, body.done, body.data]),
        calls.slice(0, 2).map(({ body }) => [body.offset, body.done, body.data]))
    }
    assert.equal(store.threadEntriesOf('original')[0]?.id, 'sent')

    store.sendToThread(thread, 'replacement', 'Edited draft', { files })
    await nextTurn()
    const edited = calls.slice(-ordinary.length)
    assert.deepEqual(edited.map(({ method }) => method), ordinary)
    assert.ok(edited.every(({ body }) => body.expectedThreadId === 'replacement'))
    assert.notEqual(edited.at(-1)?.body.clientNonce, reportNonce)
  })
}

function storeWithDeferredUpload(t: TestContext) {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const uploads: UploadRequest[] = []
  const messages: { method: 'send' | 'startThread'; body: Record<string, unknown> }[] = []
  let first!: Omit<DeferredCall<object>, 'body'>
  const stream = storeWithStream(t, async (method, body) => {
    if (method === 'hello') return hostHello
    if (method === 'upload') {
      uploads.push(body as UploadRequest)
      if (uploads.length === 1) return new Promise<object>((reply, reject) => { first = { reply, reject } })
      return {}
    }
    if (method === 'send' || method === 'startThread') messages.push({ method, body: body as Record<string, unknown> })
    if (method === 'startThread') return { botId: 'a', taskId: 'task' }
    if (method === 'send') {
      const { text, clientNonce, taskId } = body as { text: string; clientNonce: string; taskId?: string }
      const entry = restoredEntry('sent-report', 129, text, clientNonce)
      return { entry: taskId ? { ...entry, botId: 'thread' } : entry }
    }
    assert.fail(`Unexpected RPC ${method}`)
  })
  const promptsBefore = prefs.promptsSent.get()
  const daysBefore = prefs.activeDays.get()
  t.after(() => {
    prefs.promptsSent.set(promptsBefore)
    prefs.activeDays.set(daysBefore)
  })

  const open = async () => {
    await stream.connect(128, 1)
    stream.update('a', 128, 'idle')
  }
  const reopen = async (resync = false) => {
    const opened = stream.nextStream()
    if (resync) stream.send({ type: 'resync' })
    else {
      stream.drop(new HostError(0, 'Events stream disconnected'))
      await nextTurn()
      t.mock.timers.tick(1000)
    }
    await opened
    stream.send({ type: 'hello', hostId: 'host', rev: 128, catchUp: 0 })
    assert.deepEqual(stream.requests, [0, 128])
  }
  const writes = () => ({
    uploads: uploads.map(({ name, offset, done }) => ({ name, offset, done })),
    messages: messages.map(({ method }) => method),
  })
  return { ...stream, open, reopen, uploads, messages, writes, firstUpload: () => first, confirmedCount: () => prefs.promptsSent.get() - promptsBefore }
}

function assertUploadedFiles(uploads: UploadRequest[], files: OutgoingFile[], target: Pick<UploadRequest, 'botId' | 'taskId' | 'expectedThreadId'>) {
  const ids = [...new Set(uploads.map(({ uploadId }) => uploadId))]
  assert.equal(ids.length, files.length)
  let next = 0
  for (const [i, file] of files.entries()) {
    const count = Math.max(1, Math.ceil(file.data.length / uploadChunkBytes))
    const parts = uploads.slice(next, next + count)
    const bytes = parts.map(({ data }) => Buffer.from(data, 'base64'))
    assert.deepEqual(parts.map(({ data: _, ...body }, j) => ({ ...body, size: bytes[j]!.length })), Array.from({ length: count }, (_, j) => ({
      ...target, uploadId: ids[i], name: file.name, offset: j * uploadChunkBytes, done: j === count - 1,
      size: Math.min(uploadChunkBytes, file.data.length - j * uploadChunkBytes),
    })))
    assert.equal(Buffer.concat(bytes).compare(file.data), 0, `${file.name} sends all its original bytes`)
    next += count
  }
  assert.equal(uploads.length, next)
  return ids
}

type DeferredUploadStore = ReturnType<typeof storeWithDeferredUpload>

function assertChatUpload({ store, uploads, messages, confirmedCount }: DeferredUploadStore, files: OutgoingFile[], skip = 0) {
  const ids = assertUploadedFiles(uploads.slice(skip), files, { botId: 'a' })
  for (const { uploadId } of uploads.slice(0, skip)) assert.ok(!ids.includes(uploadId), 'a retry starts a fresh upload')
  assert.deepEqual(messages, [{ method: 'send', body: { botId: 'a', text: reportText, clientNonce: reportNonce, attachments: ids } }])
  assert.deepEqual(store.allEntries('a').map(({ id }) => id), ['sent-report'])
  assert.equal(confirmedCount(), 1)
}

async function assertUploadRetryable(fixture: DeferredUploadStore, files: OutgoingFile[]) {
  const { store, confirmedCount } = fixture
  const rows = store.allEntries('a')
  assert.deepEqual(rows.map(({ id, data }) => ({ id, data })), [{
    id: `local-${reportNonce}`,
    data: {
      text: reportText, status: 'failed', clientNonce: reportNonce,
      attachments: files.map(({ id, name, data }) => ({ id, name, size: data.length })),
    },
  }])
  assert.equal(confirmedCount(), 0)
  store.retry(rows[0]!)
  await nextTurn()
  assertChatUpload(fixture, files, 1)
}

for (const { boundary, files } of [
  { boundary: 'the next chunk', files: [largeReportFile, reportFile] },
  { boundary: 'the next file', files: [reportFile, largeReportFile] },
  { boundary: 'the send RPC', files: [reportFile] },
]) {
  test(`a late upload success stops before ${boundary} after the event stream reconnects`, { timeout: 5000 }, async (t) => {
    const fixture = storeWithDeferredUpload(t)
    const { store, open, reopen, writes, firstUpload } = fixture
    await open()
    const client = await store.ready()
    store.send(reportText, 'a', { files, nonce: reportNonce })
    await nextTurn()
    const inFlight = writes()
    assert.deepEqual(inFlight, { uploads: [{ name: files[0]!.name, offset: 0, done: files[0]!.data.length <= uploadChunkBytes }], messages: [] })

    await reopen()
    assert.equal(await store.ready(), client, 'the reconnect keeps the same HostClient')
    firstUpload().reply({})
    await nextTurn()

    assert.deepEqual(writes(), inFlight, 'a late success cannot start another write')
    await assertUploadRetryable(fixture, files)
  })
}

for (const failsLate of [true, false]) {
  test(`a transient upload failure cannot replay ${failsLate ? 'after a reconnect' : 'across the retry delay'}`, { timeout: 5000 }, async (t) => {
    const fixture = storeWithDeferredUpload(t)
    const { store, open, reopen, writes, firstUpload } = fixture
    const files = [largeReportFile, reportFile]
    await open()
    const client = await store.ready()
    store.send(reportText, 'a', { files, nonce: reportNonce })
    await nextTurn()
    const inFlight = writes()
    assert.deepEqual(inFlight, { uploads: [{ name: largeReportFile.name, offset: 0, done: false }], messages: [] })

    if (failsLate) await reopen()
    firstUpload().reject(new HostError(0, 'Upload connection closed'))
    await nextTurn()
    t.mock.timers.tick(499)
    await nextTurn()
    assert.deepEqual(writes(), inFlight, 'the retry delay has not elapsed')
    if (!failsLate) await reopen(true)
    assert.equal(await store.ready(), client, 'the replacement stream uses the same HostClient')
    t.mock.timers.tick(1)
    await nextTurn()

    assert.deepEqual(writes(), inFlight, 'the transient retry cannot upload or send on the replacement stream')
    await assertUploadRetryable(fixture, files)
  })
}

test('a transient upload failure retries on the same live stream', { timeout: 5000 }, async (t) => {
  const fixture = storeWithDeferredUpload(t)
  const { store, open, requests, writes, firstUpload } = fixture
  const files = [largeReportFile, reportFile]
  await open()
  store.send(reportText, 'a', { files, nonce: reportNonce })
  await nextTurn()
  const inFlight = writes()
  firstUpload().reject(new HostError(0, 'Upload temporarily unavailable'))
  await nextTurn()
  t.mock.timers.tick(499)
  await nextTurn()
  assert.deepEqual(writes(), inFlight)
  t.mock.timers.tick(1)
  await nextTurn()

  assert.deepEqual(requests, [0])
  assertChatUpload(fixture, files, 1)
})

for (const online of [true, false]) {
  test(`a chat sends every attachment ${online ? 'while online' : 'after waiting for the first stream'}`, { timeout: 5000 }, async (t) => {
    const fixture = storeWithDeferredUpload(t)
    const { store, open, writes, firstUpload } = fixture
    const files = [largeReportFile, reportFile]
    if (online) await open()
    store.send(reportText, 'a', { files, nonce: reportNonce })
    await nextTurn()
    if (!online) {
      assert.deepEqual(writes(), { uploads: [], messages: [] })
      await open()
      t.mock.timers.tick(100)
      await nextTurn()
    }
    firstUpload().reply({})
    await nextTurn()

    assertChatUpload(fixture, files)
  })
}

for (const botId of ['a', null]) {
  test(`a new thread ${botId ? 'with' : 'without'} a bot finishes its attachments after an event stream reconnect`, { timeout: 5000 }, async (t) => {
    const { store, open, reopen, uploads, messages, firstUpload } = storeWithDeferredUpload(t)
    const files = [largeReportFile, reportFile]
    await open()
    const started = store.startThread(botId, reportText, {}, files)
    await nextTurn()
    assert.equal(uploads.length, 1)
    await reopen()
    firstUpload().reply({})

    assert.deepEqual(await started, { botId: 'a', taskId: 'task' })
    const target = botId ? { botId } : {}
    const ids = assertUploadedFiles(uploads, files, target)
    assert.deepEqual(messages, [{ method: 'startThread', body: { ...target, text: reportText, setup: {}, attachments: ids } }])
  })
}

test('an existing thread finishes its attachments after an event stream reconnect', { timeout: 5000 }, async (t) => {
  const { store, open, reopen, uploads, messages, firstUpload } = storeWithDeferredUpload(t)
  const files = [largeReportFile, reportFile]
  const thread = { botId: 'a', taskId: 'task' }
  await open()
  t.after(store.watchThread('thread'))
  store.sendToThread(thread, 'thread', reportText, { files, nonce: reportNonce })
  await nextTurn()
  assert.equal(uploads.length, 1)
  await reopen()
  firstUpload().reply({})
  await nextTurn()

  const target = { ...thread, expectedThreadId: 'thread' }
  const ids = assertUploadedFiles(uploads, files, target)
  assert.deepEqual(messages, [{ method: 'send', body: { ...target, text: reportText, clientNonce: reportNonce, attachments: ids } }])
  assert.deepEqual(store.threadEntriesOf('thread').map(({ id }) => id), ['sent-report'])
})

test('an older send receipt leaves the recent chat window available for paging', { timeout: 5000 }, async (t) => {
  const fixture = await storeWithRecentWindow(t)
  const { store, disconnect, reply, refetch, entry, older, recent, loadPage, confirmedCount } = fixture
  await disconnect()
  reply({ entry })
  await nextTurn()
  await refetch()

  lookupReport(fixture, entry).reply({ entries: [entry] })
  await nextTurn()
  assert.equal(confirmedCount(), 1)
  assert.equal(store.allEntries('a').some(({ id }) => id === fixture.local.id), false)
  assert.equal(store.canLoadOlder('a'), true)

  const { loaded, read } = loadPage()
  assert.deepEqual(store.allEntries('a'), recent)
  read.reply({ entries: older })
  await loaded

  assert.deepEqual(store.allEntries('a'), [...older, ...recent])
  assert.equal(confirmedCount(), 1)
  assert.equal(store.canLoadOlder('a'), false)
})

test('an older chat page confirms a lost send when the replay tail arrives before the page', { timeout: 5000 }, async (t) => {
  const { store, loadPage, finishReplay, older, entry, confirmedCount } = await storeDuringHistoryReplay(t)
  assert.equal(store.canLoadOlder('a'), true)
  const { loaded, read } = loadPage()
  finishReplay()
  assert.equal(store.canLoadOlder('a'), true)
  read.reply({ entries: older })
  await loaded

  const copies = store.allEntries('a').filter((e) => e.data.clientNonce === reportNonce)
  assert.deepEqual(copies.map(({ id, data }) => [id, data.status ?? 'persisted']), [[entry.id, 'persisted']])
  assert.equal(confirmedCount(), 1)
  assert.equal(store.canLoadOlder('a'), false)
})

test('an older chat page arriving before the replay tail leaves history available to try again', { timeout: 5000 }, async (t) => {
  const { store, loadPage, finishReplay, older, recent, tail, confirmedCount } = await storeDuringHistoryReplay(t)
  const before = store.allEntries('a')
  const early = loadPage()
  early.read.reply({ entries: older })
  await early.loaded

  assert.deepEqual(store.allEntries('a'), before)
  assert.equal(confirmedCount(), 0)
  assert.equal(store.canLoadOlder('a'), true)
  finishReplay()
  assert.equal(store.canLoadOlder('a'), true)
  const current = loadPage()
  current.read.reply({ entries: older })
  await current.loaded

  assert.deepEqual(store.allEntries('a'), [...older, ...recent, tail])
  assert.equal(confirmedCount(), 1)
  assert.equal(store.canLoadOlder('a'), false)
})

test('a page opened during replay leaves a later same-nonce retry pending', { timeout: 5000 }, async (t) => {
  const { store, loadPage, finishReplay, older, entry, uploads, sends, confirmedCount } = await storeDuringHistoryReplay(t)
  const { loaded, read } = loadPage()
  store.retry(store.allEntries('a').at(-1)!)
  await nextTurn()
  const retry = store.allEntries('a').at(-1)!
  assert.equal(retry.data.status, 'sending')
  assert.deepEqual(uploads.map(({ data }) => data), ['AEH/', 'AEH/'])
  assert.deepEqual(sends.map(({ body }) => body.clientNonce), [reportNonce, reportNonce])

  const reports = () => store.allEntries('a').filter((row) => row.data.clientNonce === reportNonce)
  finishReplay()
  read.reply({ entries: older })
  await loaded
  assert.deepEqual(reports(), [entry, retry])
  assert.equal(confirmedCount(), 0)

  sends[1]!.reply({ entry })
  await nextTurn()
  assert.deepEqual(reports(), [entry])
  assert.equal(confirmedCount(), 1)
})

test('#606 A opens the requested task card once the replay tail arrives', { timeout: 5000 }, async (t) => {
  const { store, historyCalls, older, finishReplay } = await storeDuringHistoryReplay(t)
  const card = taskCard(2)
  const olderWithCard = older.map((entry) => entry.seq === card.seq ? card : entry)
  let finished = false
  const reveal = store.cardOf('a', card.data.task!)
  void reveal.then(() => { finished = true })
  for (let i = 0; i < 5; i++) {
    await nextTurn()
    const call = historyCalls[i]
    if (!call) break
    call.reply({ entries: olderWithCard })
  }
  await nextTurn()
  const beforeTail = historyCalls.map(({ body }) => body.beforeSeq)
  const finishedBeforeTail = finished
  assert.equal(store.allEntries('a').some(({ id }) => id === card.id), false)

  finishReplay()
  await nextTurn()
  for (const call of historyCalls.slice(beforeTail.length)) call.reply({ entries: olderWithCard })
  const revealed = await reveal
  assert.deepEqual({
    beforeTail, finishedBeforeTail, revealed: revealed?.id, requests: historyCalls.map(({ body }) => body.beforeSeq),
  }, { beforeTail: [53], finishedBeforeTail: false, revealed: card.id, requests: [53, 53] })
})

test('a task card page requested early can arrive after the replay tail', { timeout: 5000 }, async (t) => {
  const { store, historyCalls, finishReplay } = await storeDuringHistoryReplay(t)
  const card = taskCard(2)
  const reveal = store.cardOf('a', card.data.task!)
  assert.equal(historyCalls.length, 1)
  finishReplay()
  historyCalls[0]!.reply({ entries: [card] })
  assert.deepEqual(await reveal, card)
  assert.deepEqual(historyCalls.map(({ body }) => body.beforeSeq), [53])
})

for (const stop of ['stream closes', 'mirror refetches', 'replay times out'] as const) {
  test(`a task card search waiting for replay ends when the ${stop}`, { timeout: 5000 }, async (t) => {
    const { store, historyCalls, finishReplay, drop, nextStream, requests, send, setSchema } = await storeDuringHistoryReplay(t)
    const reveal = store.cardOf('a', 'task-needs-you')
    historyCalls[0]!.reply({ entries: [taskCard(2)] })
    await nextTurn()
    assert.equal(historyCalls.length, 1)

    if (stop === 'stream closes') drop()
    if (stop === 'mirror refetches') {
      const opened = nextStream()
      setSchema(3)
      send({ type: 'resync' })
      await opened
      assert.equal(requests.at(-1), 0)
      send({ type: 'hello', hostId: 'host', rev: 380, catchUp: 1 })
    }
    if (stop === 'replay times out') {
      t.after(() => storage.delete('codync-mirror-local-stream'))
      t.mock.timers.tick(20_000)
    }
    assert.equal(await reveal, undefined)
    finishReplay()
    await nextTurn()
    assert.equal(historyCalls.length, 1)
  })
}

test('a failed task card request ends without spending more history requests', { timeout: 5000 }, async (t) => {
  const { store, historyCalls, finishReplay } = await storeDuringHistoryReplay(t)
  const reveal = store.cardOf('a', 'task-needs-you')
  historyCalls[0]!.reject(new HostError(502, 'History unavailable'))
  assert.equal(await reveal, undefined)
  finishReplay()
  await nextTurn()
  assert.equal(historyCalls.length, 1)
})

for (const pageReturned of [false, true]) {
  test(`a task card search stops on target change ${pageReturned ? 'while waiting for replay' : 'while loading a page'}`, { timeout: 5000 }, async (t) => {
    const { store, historyCalls, finishReplay } = await storeDuringHistoryReplay(t)
    const card = taskCard(2)
    const nextCard = taskCard(3, 'other-task')
    const target = new AbortController()
    const reveal = store.cardOf('a', card.data.task!, target.signal)
    const page = historyCalls[0]!
    if (pageReturned) {
      page.reply({ entries: [card] })
      await nextTurn()
    }

    target.abort()
    assert.equal(await reveal, undefined)
    finishReplay()
    if (!pageReturned) page.reply({ entries: [card] })
    const next = store.cardOf('a', nextCard.data.task!)
    historyCalls[1]!.reply({ entries: [nextCard] })
    assert.deepEqual(await next, nextCard)
    assert.equal(store.allEntries('a').some(({ id }) => id === card.id), false)
    assert.deepEqual(historyCalls.map(({ body }) => body.beforeSeq), [53, 53])
  })
}

test('a task card search opens the card named by the host', async (t) => {
  const { store, connect, send } = storeWithStream(t)
  const named = taskCard(2)
  const newer = taskCard(3)
  await connect(newer.rev, 3)
  send({ type: 'bot', bot: {
    id: 'a', rev: named.rev - 1, status: 'needsYou',
    work: [{ id: named.data.task, title: 'Approve a change', status: 'needsYou', card: { id: named.id } }],
  } })
  send({ type: 'entry', entry: named })
  send({ type: 'entry', entry: newer })

  assert.deepEqual(await store.cardOf('a', named.data.task!), named)
})

test('a task card search pages on an older host and stops after five distinct pages', { timeout: 5000 }, async (t) => {
  const card = taskCard(102)
  const rows = Array.from({ length: 701 }, (_, i) => i + 1 === card.seq ? card : chatRow(i + 1))
  const cursors: number[] = []
  const { store, connect, send } = storeWithStream(t, async (method, body) => {
    if (method !== 'history') return hostHello
    const { beforeSeq, limit } = body as { beforeSeq: number; limit: number }
    cursors.push(beforeSeq)
    return { entries: rows.filter(({ seq }) => seq < beforeSeq).slice(-limit) }
  })
  const recent = chatRow(702)
  await connect(recent.rev)
  send({ type: 'entry', entry: recent })
  await connect(recent.rev + 1)

  assert.equal(await store.cardOf('a', card.data.task!), undefined)
  assert.deepEqual(cursors, [702, 602, 502, 402, 302])
  assert.equal(store.canLoadOlder('a'), true)
  assert.deepEqual(await store.cardOf('a', card.data.task!), card)
  assert.deepEqual(cursors, [702, 602, 502, 402, 302, 202])
})

test('a task card search stops when a history page does not move the cursor', { timeout: 5000 }, async (t) => {
  const { store, historyCalls, recent } = await storeWithOlderReport(t)
  const hidden = Array.from({ length: 100 }, (_, i) => ({
    ...chatRow(recent.seq - 100 + i), data: { removed: true },
  }))
  const reveal = store.cardOf('a', 'task-needs-you')
  historyCalls[0]!.reply({ entries: hidden })
  assert.equal(await reveal, undefined)
  assert.deepEqual(historyCalls.map(({ body }) => body.beforeSeq), [recent.seq])
  assert.equal(store.canLoadOlder('a'), true)
})

for (const page of ['accepted', 'aborted', 'stale'] as const) {
  test(`only an accepted history page affects rollback detection (${page})`, { timeout: 5000 }, async (t) => {
    let answer!: (result: { entries: Entry[] }) => void
    const { store, connect, send, requests } = storeWithStream(t, async (method) => {
      if (method !== 'history') return hostHello
      return new Promise((resolve) => { answer = resolve })
    }, `older-page-${page}`)
    const recent = chatRow(203)
    const card = taskCard(1)
    const edited = { ...card, rev: recent.rev + 2, data: { ...card.data, text: 'Discarded edit' } }
    await connect(recent.rev, 1)
    send({ type: 'entry', entry: recent })
    const epoch = store.syncEpoch
    const target = new AbortController()
    const search = store.cardOf('a', card.data.task!, target.signal)
    if (page === 'aborted') target.abort()
    if (page === 'stale') await connect(edited.rev, 0)
    answer({ entries: [edited] })
    assert.deepEqual(await search, page === 'accepted' ? edited : undefined)
    await nextTurn()
    assert.deepEqual(store.allEntries('a'), page === 'accepted' ? [edited, recent] : [recent])

    const restoredRev = recent.rev + 1
    await connect(restoredRev, 0)
    await nextTurn()
    assert.deepEqual(requests, page === 'accepted'
      ? [0, recent.rev, 0] : page === 'stale' ? [0, recent.rev, recent.rev] : [0, recent.rev])
    assert.equal(store.syncEpoch, epoch + (page === 'accepted' ? 1 : 0))
    if (page === 'accepted') {
      send({ type: 'hello', hostId: 'host', rev: restoredRev, catchUp: 2 })
      send({ type: 'entry', entry: card })
      send({ type: 'entry', entry: recent })
      assert.deepEqual(store.allEntries('a'), [card, recent])
    }
  })
}

test('#606 B a same-nonce retry preserves the loaded history boundary and saved attachment', { timeout: 5000 }, async (t) => {
  const { store, entry, local, recent, older, refetch, sends, uploads, historyCalls, confirmedCount } = await storeWithRecentWindow(t)
  sends[0]!.reject(new HostError(502, 'Send reply lost'))
  await nextTurn()
  await refetch()
  const failed = store.allEntries('a').at(-1)!
  assert.equal(failed.id, local.id)
  assert.equal(failed.data.status, 'failed')
  store.retry(failed)
  await nextTurn()
  assert.deepEqual(sends.map(({ body }) => body.clientNonce), [reportNonce, reportNonce])
  assert.deepEqual(uploads.map(({ data }) => data), ['AEH/', 'AEH/'])
  assert.deepEqual(sends[1]?.body.attachments, [uploads[1]?.uploadId])

  sends[1]!.reply({ entry })
  await nextTurn()
  assert.equal(confirmedCount(), 1)
  assert.equal(historyCalls.length, 0)
  assert.equal(store.canLoadOlder('a'), true)
  const firstAfterRetry = store.allEntries('a')[0]?.seq
  const paged = store.loadOlder('a')
  const page = historyCalls[0]!
  page.reply({ entries: older.filter(({ seq }) => seq < Number(page.body.beforeSeq)) })
  await paged

  assert.deepEqual({
    firstAfterRetry, page: page.body, includes52: store.allEntries('a').some(({ seq }) => seq === 52),
  }, { firstAfterRetry: 53, page: { botId: 'a', beforeSeq: 53, limit: 100 }, includes52: true })
  assert.deepEqual(store.allEntries('a'), [...older, ...recent])
  assert.deepEqual(store.allEntries('a').filter(({ data }) => data.clientNonce === reportNonce).map(reportDetails), [reportDetails(entry)])
  assert.equal(confirmedCount(), 1)
})

test('#606 C a legacy page confirms a lost send only after replay ends', { timeout: 5000 }, async (t) => {
  const { store, entry, local, older, send, loadPage, reports, historyCalls, confirmedCount } = await storeDuringLegacyHistoryReplay(t)
  const { loaded, read } = loadPage()
  read.reply({ entries: older })
  await loaded

  assert.deepEqual(reports().map(({ id, data }) => [id, data.status]), [[entry.id, undefined], [local.id, 'failed']])
  assert.equal(store.canLoadOlder('a'), false)
  send({ type: 'entry', entry: chatRow(253) })
  assert.equal(confirmedCount(), 0, 'the hello revision alone leaves the send unconfirmed')
  assert.equal(reports().length, 2)

  send({ type: 'entry', entry: chatRow(254) })
  await nextTurn()
  assert.deepEqual({ rows: reports().map(({ id }) => id), confirmed: confirmedCount(), requests: historyCalls.length },
    { rows: [entry.id], confirmed: 1, requests: 1 })
  assert.deepEqual(reports().map(reportDetails), [reportDetails(entry)])
  assert.equal(store.canLoadOlder('a'), false)
})

for (const receipt of ['late', 'pending'] as const) {
  test(`a legacy page confirms once when the send reply ${receipt === 'late' ? 'arrived late' : 'fails after the page'}`, { timeout: 5000 }, async (t) => {
    const { entry, older, sends, loadPage, finishReplay, reports, historyCalls, confirmedCount } = await storeDuringLegacyHistoryReplay(t, receipt)
    const { loaded, read } = loadPage()
    read.reply({ entries: older })
    await loaded
    if (receipt === 'pending') {
      sends[0]!.reject(new HostError(502, 'Send reply lost'))
      await nextTurn()
    }
    assert.equal(reports().length, 2)
    assert.equal(confirmedCount(), 0)

    finishReplay()
    assert.deepEqual(reports(), [entry])
    assert.equal(confirmedCount(), 1)
    assert.equal(historyCalls.length, 1)
  })
}

for (const host of ['host', 'replacement-host']) {
  test(`a legacy page cannot confirm a send after ${host === 'host' ? 'a stream reopen' : 'a host replacement'}`, { timeout: 5000 }, async (t) => {
    const fixture = await storeDuringLegacyHistoryReplay(t)
    const { store, local, entry, older, replay, connect, loadPage, finishReplay, reports, historyCalls, uploads, confirmedCount } = fixture
    t.after(() => storage.clear())
    const { loaded, read } = loadPage()
    read.reply({ entries: older })
    await loaded
    assert.equal(reports().length, 2)

    await connect(380, undefined, host)
    replay({ type: 'entry', entry: chatRow(254) })
    finishReplay()
    const failed = reports().find(({ id }) => id === local.id)
    assert.equal(failed?.data.status, 'failed')
    assert.deepEqual(reports().map(({ id }) => id), host === 'host' ? [entry.id, local.id] : [local.id])
    assert.equal(confirmedCount(), 0)
    assert.equal(historyCalls.length, 1)
    store.retry(failed!)
    await nextTurn()
    assert.deepEqual(uploads.map(({ data }) => data), ['AEH/', 'AEH/'])
  })
}

for (const pageReturned of [false, true]) {
  test(`a legacy page cannot confirm a retry started ${pageReturned ? 'after' : 'during'} the request`, { timeout: 5000 }, async (t) => {
    const { store, entry, older, sends, loadPage, finishReplay, reports, historyCalls, confirmedCount } = await storeDuringLegacyHistoryReplay(t)
    const { loaded, read } = loadPage()
    if (pageReturned) {
      read.reply({ entries: older })
      await loaded
    }
    store.retry(reports().at(-1)!)
    await nextTurn()
    const retry = reports().at(-1)!
    assert.equal(retry.data.status, 'sending')
    if (!pageReturned) {
      read.reply({ entries: older })
      await loaded
    }

    finishReplay()
    assert.deepEqual(reports(), [entry, retry])
    assert.equal(confirmedCount(), 0)
    assert.equal(historyCalls.length, 1)
    sends[1]!.reply({ entry })
    await nextTurn()
    assert.deepEqual(reports(), [entry])
    assert.equal(confirmedCount(), 1)
  })
}

for (const evidence of ['missing', 'removed in history', 'removed during replay', 'removed despite an old echo'] as const) {
  test(`a legacy replay leaves a send pending when the saved row is ${evidence}`, { timeout: 5000 }, async (t) => {
    const { local, entry, older, send, loadPage, finishReplay, reports, historyCalls, confirmedCount } = await storeDuringLegacyHistoryReplay(t)
    const removed: Entry = { ...entry, rev: 380, data: { ...entry.data, removed: true } }
    const row = evidence === 'missing' ? chatRow(entry.seq) : evidence === 'removed during replay' ? entry : removed
    const { loaded, read } = loadPage()
    read.reply({ entries: older.map((e) => e === entry ? row : e) })
    await loaded
    if (evidence === 'removed during replay') {
      assert.equal(reports().length, 2)
      send({ type: 'entry', entry: removed })
    }
    if (evidence === 'removed despite an old echo') send({ type: 'entry', entry })

    finishReplay()
    assert.deepEqual(reports().map(({ id, data }) => [id, data.status]), [[local.id, 'failed']])
    assert.equal(confirmedCount(), 0)
    assert.equal(historyCalls.length, 1)
  })
}

test('a late legacy lookup cannot confirm a row superseded by a deletion', { timeout: 5000 }, async (t) => {
  const { local, entry, older, loadPage, send, finishReplay, reports, historyCalls, confirmedCount } =
    await storeDuringLegacyHistoryReplay(t, 'late')
  const { loaded, read } = loadPage()
  read.reply({ entries: older })
  await loaded
  send({ type: 'entry', entry: { ...entry, rev: 380, data: { ...entry.data, removed: true } } })
  finishReplay()

  const point = historyCalls[1]!
  assert.deepEqual(point.body, { botId: 'a', beforeSeq: 3, limit: 1 })
  point.reply({ entries: [entry] })
  await nextTurn()
  assert.deepEqual(reports().map(({ id, data }) => [id, data.status]), [[local.id, 'failed']])
  assert.equal(confirmedCount(), 0)
})

test('a legacy reconnect can page while a late send still needs replay evidence', { timeout: 5000 }, async (t) => {
  const { store, startSend, connect, send, requests, historyCalls, confirmedCount } = storeWithDeferredSend(t)
  const { local, entry, reply } = await startSend(2)
  const recent = chatRow(202)
  send({ type: 'entry', entry: recent })
  await connect(recent.rev + 1)
  assert.deepEqual(requests, [0, recent.rev])
  reply({ entry })
  await nextTurn()
  assert.equal(historyCalls.length, 0)

  const loaded = store.loadOlder('a')
  const page = historyCalls[0]!
  assert.deepEqual(page.body, { botId: 'a', beforeSeq: 202, limit: 100 })
  const older = Array.from({ length: 100 }, (_, i) => chatRow(i + 102))
  page.reply({ entries: older })
  await loaded
  assert.deepEqual(store.allEntries('a'), [...older, recent, local])
  assert.equal(store.canLoadOlder('a'), true)
  assert.equal(confirmedCount(), 0)

  send({ type: 'entry', entry: chatRow(203) })
  assert.equal(historyCalls.length, 1, 'a frame at the hello revision does not prove replay completion')
  send({ type: 'entry', entry: chatRow(204) })
  const lookup = historyCalls[1]!
  assert.deepEqual(lookup.body, { botId: 'a', beforeSeq: 3, limit: 1 })
  assert.equal(confirmedCount(), 0)
  lookup.reply({ entries: [entry] })
  await nextTurn()
  assert.deepEqual(store.allEntries('a'), [...older, recent, chatRow(203), chatRow(204)])
  assert.equal(confirmedCount(), 1)
})

test('the first chat history request can load a send when no saved row is held yet', { timeout: 5000 }, async (t) => {
  const { store, startSend, historyCalls, confirmedCount } = storeWithDeferredSend(t)
  const { entry } = await startSend(2)
  const loaded = store.loadOlder('a')
  const page = historyCalls[0]!
  assert.deepEqual(page.body, { botId: 'a', beforeSeq: Number.MAX_SAFE_INTEGER, limit: 100 })
  const rows = [chatRow(1), entry]
  page.reply({ entries: rows })
  await loaded
  assert.deepEqual(store.allEntries('a'), rows)
  assert.equal(confirmedCount(), 1)
  assert.equal(store.canLoadOlder('a'), false)
})

for (const failedFirst of [true, false]) {
  test(`loading older chat history confirms a send whose reply was lost ${failedFirst ? 'before' : 'during'} the page request`, { timeout: 5000 }, async (t) => {
    const { store, earlier, entry, recent, loadPage, failSend, uploads, sends, confirmedCount } = await storeWithOlderReport(t)
    const started = failedFirst ? undefined : loadPage()
    const failed = await failSend()
    const { loaded, read } = started ?? loadPage()
    assert.deepEqual(store.allEntries('a'), [recent, failed])
    assert.equal(confirmedCount(), 0)

    read.reply({ entries: [earlier, entry] })
    await loaded
    assert.deepEqual({ rows: store.allEntries('a').map(({ id }) => id), confirmed: confirmedCount() }, {
      rows: [earlier.id, entry.id, recent.id], confirmed: 1,
    }, 'the saved report replaces the failed local row on the current page')
    assert.deepEqual(store.allEntries('a'), [earlier, entry, recent])
    assert.equal(store.canLoadOlder('a'), false)
    store.retry(failed)
    await nextTurn()
    assert.equal(uploads.length, 1, 'confirmation releases the original upload bytes')
    assert.equal(sends.length, 1)
  })
}

for (const replaceHost of [false, true]) {
  test(`an older chat page is stale after ${replaceHost ? 'a host change' : 'a same-host stream reopen'}`, { timeout: 5000 }, async (t) => {
    const { store, earlier, entry, recent, loadPage, failSend, connect, nextStream, drop, send, requests, confirmedCount } = await storeWithOlderReport(t)
    t.after(() => storage.clear())
    await failSend()
    const { loaded, read } = loadPage()

    if (replaceHost) {
      await connect(recent.rev, 0, 'other-host')
      send({ type: 'entry', entry: recent })
    } else {
      const opened = nextStream()
      drop()
      await nextTurn()
      t.mock.timers.tick(1000)
      await opened
      send({ type: 'hello', hostId: 'host', rev: recent.rev, catchUp: 0 })
    }
    assert.deepEqual(requests, [0, recent.rev])
    const current = store.allEntries('a')
    read.reply({ entries: [earlier, entry] })
    await loaded
    assert.deepEqual(store.allEntries('a'), current)
    assert.equal(confirmedCount(), 0)
    assert.equal(store.canLoadOlder('a'), true, 'the abandoned page does not exhaust current history')

    const fresh = loadPage()
    fresh.read.reply({ entries: [earlier] })
    await fresh.loaded
    assert.deepEqual(store.allEntries('a'), [earlier, ...current])
    assert.equal(store.canLoadOlder('a'), false)
  })
}

test('loading older chat history after a local discard only adds the persisted rows', { timeout: 5000 }, async (t) => {
  const { store, earlier, entry, recent, loadPage, failSend, confirmedCount } = await storeWithOlderReport(t)
  const failed = await failSend()
  const { loaded, read } = loadPage()
  store.discard(failed)
  read.reply({ entries: [earlier, entry] })
  await loaded
  assert.deepEqual(store.allEntries('a'), [earlier, entry, recent])
  assert.equal(confirmedCount(), 0)
})

test('an older chat page leaves a newer same-nonce retry and its upload bytes alone', { timeout: 5000 }, async (t) => {
  const { store, earlier, entry, recent, loadPage, failSend, uploads, sends, confirmedCount } = await storeWithOlderReport(t)
  const failed = await failSend()
  const { loaded, read } = loadPage()
  store.retry(failed)
  await nextTurn()
  const replacement = store.allEntries('a').at(-1)!
  assert.equal(replacement.data.status, 'sending')
  assert.equal(sends.length, 2)

  read.reply({ entries: [earlier, entry] })
  await loaded
  assert.deepEqual(store.allEntries('a'), [earlier, entry, recent, replacement])
  assert.equal(confirmedCount(), 0)
  const retryable = await failSend(1)
  store.retry(retryable)
  await nextTurn()
  assert.deepEqual(uploads.map(({ data }) => data), ['AEH/', 'AEH/', 'AEH/'])
  assert.deepEqual(sends.map(({ body }) => body.clientNonce), [reportNonce, reportNonce, reportNonce])
})

test('an online send is confirmed once by the RPC without an echo', async (t) => {
  const { store, startSend, confirmedCount } = storeWithDeferredSend(t)
  const { entry, reply } = await startSend()
  assert.equal(confirmedCount(), 0)
  reply({ entry })
  await nextTurn()
  assert.deepEqual(store.allEntries('a'), [entry])
  assert.equal(confirmedCount(), 1)
})

for (const echoFirst of [true, false]) {
  test(`an online send is confirmed once with ${echoFirst ? 'echo before RPC' : 'RPC before echo'}`, async (t) => {
    const { store, startSend, send, uploads, sends, confirmedCount } = storeWithDeferredSend(t)
    const { entry, reply } = await startSend()
    const echoed: Entry = { ...entry, rev: 130, updatedAt: 130, data: { ...entry.data, status: 'sent' } }
    assert.equal(confirmedCount(), 0)
    if (echoFirst) {
      send({ type: 'entry', entry: echoed })
      assert.deepEqual(store.allEntries('a'), [echoed])
      reply({ entry })
    } else {
      reply({ entry })
      await nextTurn()
      assert.deepEqual(store.allEntries('a'), [entry])
      send({ type: 'entry', entry: echoed })
    }
    await nextTurn()
    assert.deepEqual(store.allEntries('a'), [echoed])
    assert.equal(confirmedCount(), 1)
    send({ type: 'entry', entry: echoed })
    assert.deepEqual(store.allEntries('a'), [echoed])
    assert.equal(confirmedCount(), 1)
    assert.equal(uploads.length, 1)
    assert.equal(sends.length, 1)
  })
}

for (const confirmedBy of ['RPC', 'history']) {
  test(`a restore at the event cursor recovers the files of a send confirmed by ${confirmedBy}`, { timeout: 5000 }, async (t) => {
    const { store, startSend, disconnect, reopen, send, update, nextStream, requests, uploads, sends, historyCalls } = storeWithDeferredSend(t)
    const { local, entry, reply } = await startSend()
    if (confirmedBy === 'history') {
      const page = store.loadOlder('a')
      historyCalls[0]!.reply({ entries: [entry] })
      await page
    } else {
      reply({ entry })
      await nextTurn()
    }
    assert.deepEqual(store.allEntries('a'), [entry])
    const epoch = store.syncEpoch

    await disconnect()
    await reopen()
    const rebuild = nextStream()
    send({ type: 'hello', hostId: 'host', rev: 128, catchUp: 0 })
    assert.equal(store.syncEpoch, epoch + 1, 'the acknowledged send was newer than the restored host')
    await rebuild
    assert.deepEqual(requests, [0, 128, 0], 'the receipt did not advance the event cursor')
    send({ type: 'hello', hostId: 'host', rev: 128, catchUp: 1 })
    update('a', 127, 'idle')
    const [failed] = store.allEntries('a')
    assert.deepEqual(failed, { ...local, data: { ...local.data, status: 'failed' } })
    assert.equal(sends.length, 1, 'recovery does not automatically resend')

    store.retry(failed!)
    await nextTurn()
    assert.equal(uploads.length, 2)
    assert.equal(sends.length, 2)
    const uploadId = uploads[1]?.uploadId
    assert.deepEqual(uploads[1], { ...uploads[0], uploadId })
    assert.deepEqual(sends[1]?.body, { ...sends[0]!.body, attachments: [uploadId] })
  })
}

test('a replacement host keeps its draft file scope when the window reopens', async (t) => {
  t.after(() => storage.clear())
  const key = 'codync-mirror-local-stream'
  storage.delete(key)
  const first = storeWithStream(t)
  await first.connect(12, 0)
  first.send({ type: 'hello', hostId: 'replacement', rev: 1, catchUp: 0 })
  const saved = JSON.parse(storage.get(key)!)
  assert.equal(saved.hostId, 'replacement')
  assert.ok(saved.draftFileGeneration)
  first.store.retire()
  const reopened = storeWithStream(t)
  await reopened.connect(1, 0, 'replacement')
  reopened.store.saveCache()
  assert.equal(JSON.parse(storage.get(key)!).draftFileGeneration, saved.draftFileGeneration)
  reopened.send({ type: 'hello', hostId: 'third', rev: 1, catchUp: 0 })
  assert.notEqual(JSON.parse(storage.get(key)!).draftFileGeneration, saved.draftFileGeneration)
})

test('a new host hello rejects a send success from the previous host', { timeout: 5000 }, async (t) => {
  const { store, startSend, disconnect, reopen, send, update, uploads, sends, confirmedCount } = storeWithDeferredSend(t)
  t.after(() => storage.clear())
  const { entry, reply } = await startSend()
  await disconnect()
  await reopen()
  send({ type: 'hello', hostId: 'replacement-host', rev: 130, catchUp: 1 })
  update('a', 128, 'idle')
  const current = store.allEntries('a')

  reply({ entry })
  await nextTurn()
  assert.deepEqual(store.allEntries('a'), current)
  assert.equal(confirmedCount(), 0)
  assert.equal(uploads.length, 1)
  assert.equal(sends.length, 1)
})

test('a restored chat ignores abandoned send and bot replies and can resend with the same files and nonce', async (t) => {
  const calls: { method: string; body: Record<string, unknown>; reply: (answer: unknown) => void }[] = []
  const { store, send, connect, update } = storeWithStream(t, async (method, body) => {
    if (method === 'hello') return hostHello
    if (method === 'upload') {
      calls.push({ method, body: body as Record<string, unknown>, reply: () => {} })
      return {}
    }
    return new Promise((reply) => calls.push({ method, body: body as Record<string, unknown>, reply }))
  })
  await connect(130, 1)
  update('a', 128, 'idle')
  store.send('Pending text', 'a', { nonce: 'same-nonce', files: [{ id: 'file', name: 'report.txt', data: Uint8Array.of(65) }] })
  const save = store.save(draftOf(store.bots.get('a')!)).then(() => true, () => false)
  await nextTurn()
  const oldSend = calls.find((c) => c.method === 'send')!
  const oldSave = calls.find((c) => c.method === 'updateBot')!
  assert.ok(oldSend && oldSave)

  await connect(26, 0)
  await nextTurn()
  send({ type: 'hello', hostId: 'host', rev: 26, catchUp: 1 })
  update('a', 21, 'idle')
  oldSave.reply({ bot: { id: 'a', name: 'Obsolete name', rev: 130, status: 'idle' } })
  await nextTurn()
  assert.deepEqual(store.allEntries('a').map((e) => [e.id, e.data.status]), [['local-same-nonce', 'failed']])
  assert.equal(store.bots.get('a')?.rev, 21)
  assert.equal(await save, false)

  const local = store.allEntries('a')[0]!
  store.retry(local)
  await nextTurn()
  const retried = calls.filter((c) => c.method === 'send').at(-1)!
  assert.notEqual(retried, oldSend)
  assert.equal(retried.body.clientNonce, 'same-nonce')
  assert.equal(retried.body.text, 'Pending text')
  assert.deepEqual(calls.filter((c) => c.method === 'upload').map((c) => c.body.data), ['QQ==', 'QQ=='])
  oldSend.reply({ entry: restoredEntry('lost', 129, 'Old reply', 'same-nonce') })
  await nextTurn()
  assert.deepEqual(store.allEntries('a').map((e) => [e.id, e.data.status]), [['local-same-nonce', 'sending']])
  const confirmed = restoredEntry('confirmed', 23, 'Pending text', 'same-nonce')
  send({ type: 'entry', entry: confirmed })
  retried.reply({ entry: confirmed })
  await nextTurn()
  assert.deepEqual(store.allEntries('a').map((e) => e.id), ['confirmed'])
})

for (const quoteExists of [true, false]) {
  const name = quoteExists ? 'a restored retry keeps a quote outside the loaded chat' : 'a failed retry preserves the draft when its quote is missing'
  test(name, async (t) => {
    const { store, send, connect, update, uploads, sends, confirmedCount } = storeWithDeferredSend(t)
    const replyTo = { id: 'older-message', author: 'a', text: 'selected part', part: true }
    await connect(130, 1)
    update('a', 128, 'idle')
    store.send(reportText, 'a', { nonce: reportNonce, files: [reportFile], replyTo })
    await nextTurn()

    await connect(26, 0)
    await nextTurn()
    send({ type: 'hello', hostId: 'host', rev: 26, catchUp: 1 })
    update('a', 21, 'idle')
    const [local] = store.allEntries('a')
    assert.equal(local?.data.status, 'failed')
    assert.deepEqual(local.data.replyTo, replyTo)
    store.retry(local)
    await nextTurn()

    const { body, reply, reject } = sends[1]!
    const uploadId = uploads.at(-1)!.uploadId as string
    assert.equal(body.replyTo, replyTo.id)
    assert.equal(body.replyPart, replyTo.text)
    assert.equal(body.text, reportText)
    assert.equal(body.clientNonce, reportNonce)
    assert.deepEqual(body.attachments, [uploadId])
    assert.equal(uploads.at(-1)?.data, 'AEH/')
    if (!quoteExists) {
      reject(new HostError(400, 'unknown message'))
      await nextTurn()
      assert.deepEqual(store.allEntries('a').map(({ data }) => data), [local.data])
      assert.equal(sends.length, 2, 'no automatic resend without the quote')
      return
    }

    const saved = restoredEntry('saved-reply', 27, reportText, reportNonce)
    saved.data.attachments = [{ ...reportAttachment, id: uploadId }]
    saved.data.replyTo = replyTo
    send({ type: 'entry', entry: saved })
    reply({ entry: saved })
    await nextTurn()
    assert.deepEqual(store.allEntries('a'), [saved])
    assert.equal(confirmedCount(), 1)
  })
}

test('restored send receipts leave a different draft and its files alone', async (t) => {
  let oldReply!: (answer: unknown) => void
  const { store, send, connect, update } = storeWithStream(t, async (method) => {
    if (method === 'send') return new Promise((resolve) => { oldReply = resolve })
    return hostHello
  })
  await connect(130, 1)
  update('a', 128, 'idle')
  store.send('Already stored', 'a', { nonce: 'present' })
  await nextTurn()
  store.composerDrafts.set('a', 'New draft')
  t.after(() => storage.clear())
  const file = { id: 'file', name: 'draft.txt', data: Uint8Array.of(65) }
  const drafts = store.draftFiles
  drafts.set('a', [file])
  assert.deepEqual(drafts.get('another-chat'), [])

  await connect(24, 0)
  await nextTurn()
  send({ type: 'hello', hostId: 'host', rev: 24, catchUp: 2 })
  update('a', 20, 'idle')
  send({ type: 'entry', entry: restoredEntry('confirmed', 21, 'Already stored', 'present') })
  oldReply({ entry: restoredEntry('obsolete', 129, 'Obsolete reply', 'present') })
  await nextTurn()
  assert.deepEqual(store.allEntries('a').map((e) => e.id), ['confirmed'])
  assert.equal(store.composerDrafts.get('a'), 'New draft')
  assert.deepEqual(store.draftFiles.get('a'), [file])

  await connect(24, 0, 'another-host')
  drafts.set('a', [file])
  assert.deepEqual(store.draftFiles.get('a'), [])
})

test('a refused pre-restore roster update cannot undo the restored lead', async (t) => {
  let rejectLead!: (reason: Error) => void
  const { store, send, connect, update } = storeWithStream(t, async (method) => {
    if (method === 'setLead') return new Promise((_resolve, reject) => { rejectLead = reject })
    return hostHello
  })
  await connect(130, 1)
  update('a', 128, 'idle')
  store.setLead(store.bots.get('a')!)
  await nextTurn()

  await connect(24, 0)
  await nextTurn()
  send({ type: 'hello', hostId: 'host', rev: 24, catchUp: 1 })
  send({ type: 'bot', bot: { id: 'a', rev: 21, lead: true } })
  rejectLead(new Error('Abandoned request'))
  await nextTurn()
  assert.equal(store.bots.get('a')?.lead, true)
  assert.equal(store.lastError, null)
})

test('older buffered bot states and duplicate replies stay quiet after catch-up', async (t) => {
  const { store, send, connect, update } = storeWithStream(t)
  await connect(110, 0)
  assert.equal(update('kept', 111, 'idle', 'already-held'), 'already-held')
  store.consumeCompletion('kept', 'already-held')
  await connect(120, 4)
  assert.equal(update('replayed', 116, 'idle', 'in-snapshot'), null)
  send({ type: 'bot', rev: 117, bot: { id: 'deleted', rev: 117, deleted: true } })
  send({ type: 'futureEvent' })
  send({ type: 'usage', usage: { providers: [] } })

  assert.equal(update('kept', 109, 'idle', 'older-reply'), null)
  assert.equal(update('kept', 110, 'working', null), null)
  assert.equal(update('kept', 111, 'idle', 'already-held'), null)
  assert.equal(update('kept', 112, 'working', null), null)
  assert.equal(update('replayed', 113, 'working', null), null)
  send({ type: 'bot', rev: 114, bot: { id: 'deleted', rev: 114, status: 'working' } })
  assert.equal(store.bots.has('deleted'), false)
  assert.equal(update('kept', 115, 'idle', 'already-held'), null)
  assert.equal(update('replayed', 118, 'working', null), null)
  assert.equal(update('replayed', 119, 'idle', 'in-snapshot'), null)
  assert.equal(update('replayed', 121, 'idle', 'in-snapshot'), null, 'later metadata stays quiet')
})

test('the transcript fallback uses the count when present and the hello revision otherwise', async (t) => {
  const { connect, update } = storeWithStream(t)
  await connect(120, 1)
  assert.equal(update('a', 117, 'working'), null)
  assert.equal(update('a', 119, 'idle'), undefined)

  await connect(130)
  assert.equal(update('a', 129, 'working'), null)
  assert.equal(update('a', 130, 'idle'), null)
  assert.equal(update('a', 131, 'working'), undefined)
})

test('room failures reach the island only for a new live member failure', async (t) => {
  const { store, connect, send, nextStream } = storeWithStream(t)
  await connect(100, 3)
  send({ type: 'bot', bot: { id: 'member', rev: 89 } })
  send({ type: 'bot', bot: { id: 'room', kind: 'group', members: ['member'], rev: 90 } })
  const notice = (id: string, rev: number, data: Entry['data'], kind = 'notice', botId = 'room') =>
    send({ type: 'entry', entry: { id, seq: rev, rev, botId, kind, turn: 1, createdAt: rev, updatedAt: rev, data } })
  const error = { style: 'error', author: 'member', stopReason: 'error', text: 'Room failure' }
  notice('replayed', 99, error)
  notice('stop', 101, { ...error, style: 'info', stopReason: 'cancelled' })
  notice('other-error', 102, { ...error, stopReason: undefined })
  notice('complete', 103, { author: 'member', final: true }, 'agent')
  notice('direct', 104, error, 'notice', 'member')
  const pending = () => store.roomFailuresFor('member').map(({ id }) => id)
  assert.deepEqual(pending(), [])
  notice('live', 105, error)
  assert.deepEqual(pending(), ['live'])
  await connect(106, 1)
  notice('live', 105, error)
  notice('live', 107, error)
  assert.deepEqual(pending(), ['live'], 'reconnecting preserves the pending live failure without duplicating it')
  const resync = nextStream()
  send({ type: 'resync' })
  const resumed = await resync
  resumed({ type: 'hello', hostId: 'host', rev: 107, catchUp: 0 })
  assert.deepEqual(pending(), ['live'], 'lag recovery also keeps the undelivered failure')
  store.consumeRoomFailure('member', 'live')
  notice('live', 108, error)
  assert.deepEqual(pending(), [], 'replayed and updated entries stay quiet')
  notice('new', 109, { ...error, stopReason: 'start_failed' })
  assert.deepEqual(pending(), ['new'])

  const pair = { id: 'pair', kind: 'group', members: ['member', 'peer'], conversation: { peer: null }, rev: 110 }
  send({ type: 'bot', bot: pair })
  notice('pair-failure', 111, error, 'notice', 'pair')
  assert.deepEqual(pending(), ['new'], 'a bot conversation cannot add a room notice')
})

async function islandWithStores(t: TestContext, ...stores: InstanceType<typeof BotStore>[]) {
  const { AppModel } = await import('./app-model.ts')
  const { publishIslandSummary } = await import('../views/island-summary.ts')
  const { IslandModel } = await import('../views/island/island-model.ts')
  const app = new AppModel(false)
  app.computers = stores.map((store) => store.computer)
  for (const store of stores) app.stores.set(store.computer.id, store)
  const opened: string[] = []
  const tracked: AnalyticsEvent[] = []
  let receiveSummary: (summary: IslandSummary) => void
  let latest: IslandSummary = { bots: [], permissions: [], usage: [] }
  let delivery: 'immediate' | 'held' = 'immediate'
  const oldWindow = globalThis.window
  Object.assign(globalThis, { window: { addEventListener: () => {}, innerWidth: 720, codync: {
    platform: 'darwin',
    speech: { available: false },
    island: {
      onScreen: () => {}, onHover: () => {}, onKey: () => {}, onVoiceKey: () => {}, setShape: () => {},
      openBot: (ref: string) => opened.push(ref),
      track: (event: AnalyticsEvent) => tracked.push(event),
      onSummary: (cb: typeof receiveSummary) => { receiveSummary = cb },
      state: async () => ({ screen: { notch: null }, summary: latest }),
      setSummary: (summary: IslandSummary) => {
        latest = summary
        if (delivery === 'immediate') receiveSummary(summary)
      },
    },
  } } })
  t.after(() => {
    globalThis.window = oldWindow
    storage.clear()
  })
  const island = new IslandModel()
  island.start()
  const publish = (when: typeof delivery = 'immediate') => {
    delivery = when
    publishIslandSummary(app)
    return latest
  }
  const deliver = (summary: IslandSummary) => receiveSummary(summary)
  return { app, island, notice: () => island.notice, opened, tracked, publish, deliver }
}

type IslandTestStream = ReturnType<typeof storeWithStream>

async function islandWithTurn(t: TestContext, { preview, working, call }: {
  preview?: Partial<Bot>; working?: Partial<Bot>; call?: HostTransport['call']
} = {}, ...otherStores: InstanceType<typeof BotStore>[]) {
  const stream = storeWithStream(t, call)
  const view = await islandWithStores(t, stream.store, ...otherStores)
  const update = (rev: number, row: Partial<Bot>) => stream.send({ type: 'bot', bot: {
    id: 'a', rev, completionReplyId: null, lastMessage: 'Earlier own-chat reply', lastAt: 80, ...preview, ...row,
  } })
  await stream.connect(100, 1)
  update(100, { status: 'idle' })
  view.publish()
  update(101, { status: 'working', workingChat: 'room', startedAt: 90, ...working })
  const finish = (rev = 102, row: Partial<Bot> = {}) => update(rev, { status: 'idle', ...row })
  return { ...stream, ...view, finish }
}

test('the Island reports an old own-chat preview blocked at a live away finish, once and without content', async (t) => {
  const { islandMode } = await import('@shared/island')
  const { island, notice, publish, tracked, finish } = await islandWithTurn(t)
  publish()
  assert.equal(island.summary.bots[0]?.chat, 'working')
  assert.equal(island.summary.bots[0]?.away, true)

  finish()
  publish()
  const bot = island.summary.bots[0]!
  assert.equal(bot.chat, 'idle', 'the old status-only path would make a finished notice')
  assert.equal(bot.detail, 'Earlier own-chat reply', 'the old finished card drew this roster detail')
  assert.equal(islandMode(island.summary, { open: false, peek: false, tab: 'auto', deferred: new Set(),
    notice: { kind: 'finished', ref: bot.ref } }), 'finished')
  assert.equal(notice(), null)
  assert.deepEqual(tracked, [{ event: 'island_stale_away_reply_blocked' }])

  publish()
  finish(103)
  publish()
  assert.equal(tracked.length, 1, 'republishing and later idle updates do not report again')
})

test('the Island reports a blocked stale away preview while keeping another bot’s real banner', async (t) => {
  const { FINISHED_MS } = await import('@shared/island')
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'] })
  const view = await islandWithTurn(t)
  const { island, notice, publish, send, finish, tracked } = view
  send({ type: 'bot', bot: { id: 'b', rev: 102, status: 'working', completionReplyId: null } })
  publish()
  completeForIsland(view, 'b', 'Fresh direct reply', 103)
  publish()
  const banner = notice()
  assert.deepEqual(banner, { kind: 'finished', ref: 'stream/b', replyId: 'Fresh direct reply', text: 'Fresh direct reply' })
  assert.deepEqual(tracked, [])
  t.mock.timers.tick(FINISHED_MS - 1)

  finish(105)
  publish()
  assert.equal(island.summary.bots.find(({ ref }) => ref === 'stream/a')?.staleAwayPreview?.fromRev, 101)
  assert.equal(notice(), banner)
  assert.equal(island.mode, 'finished')
  assert.deepEqual(tracked, [{ event: 'island_stale_away_reply_blocked' }])

  publish()
  finish(106)
  publish()
  t.mock.timers.tick(1)
  assert.equal(notice(), null, 'the original banner expires on schedule and no stale banner is queued')
  assert.equal(tracked.length, 1)
})

test('the Island ignores a stale away preview coalesced with another Host’s mirror reset', async (t) => {
  const other = storeWithStream(t, undefined, 'other')
  await other.connect(100, 0)
  const { island, notice, publish, finish, tracked } = await islandWithTurn(t, {}, other.store)
  publish()
  const epoch = island.summary.mirrorEpochs?.other

  await other.connect(101, 0, 'replacement')
  finish()
  publish()
  assert.notEqual(island.summary.mirrorEpochs?.other, epoch)
  assert.equal(island.summary.bots.find(({ ref }) => ref === 'stream/a')?.staleAwayPreview?.fromRev, 101)
  assert.equal(notice(), null)
  assert.deepEqual(tracked, [])
})

for (const control of ['catch-up', 'reconnect', 'missing Island baseline', 'missing turn start', 'expiry', 'hide and show',
  'local hide and show', 'Bots tab', 'user preview', 'missing preview', 'new preview', 'work summary'] as const) {
  test(`the Island stale away preview diagnostic ignores ${control}`, async (t) => {
    const { FINISHED_MS } = await import('@shared/island')
    t.mock.timers.enable({ apis: ['Date', 'setTimeout'] })
    const preview = control === 'user preview' ? { lastMessage: 'You: Earlier message' }
      : control === 'missing preview' ? { lastMessage: null } : {}
    const working = control === 'missing turn start' ? { startedAt: null } : {}
    const { connect, finish, island, publish, tracked, send, store } = await islandWithTurn(t, { preview, working })
    if (control !== 'missing Island baseline') publish()
    if (control === 'catch-up') await connect(102, 1)
    if (control === 'reconnect') await connect(101, 0)
    if (control === 'Bots tab') island.setTab('bots')
    if (control === 'hide and show') finish(102, { hidden: true })
    if (control === 'local hide and show') {
      store.setHidden(store.bots.get('a')!, true)
      store.setHidden(store.bots.get('a')!, false)
    }
    if (control === 'work summary') {
      send({ type: 'bot', bot: { id: 'a', rev: 102, status: 'idle', completionReplyId: null, lastAt: 80,
        lastMessage: 'Earlier own-chat reply', work: [{ id: 'task', status: 'working' }] } })
    } else {
      finish(control === 'hide and show' ? 103 : 102, control === 'new preview' ? { lastAt: 95, lastMessage: 'New message' } : {})
    }
    if (control === 'expiry') t.mock.timers.tick(FINISHED_MS)
    publish()
    if (control === 'work summary') assert.notEqual(island.summary.bots[0]?.detail, 'Earlier own-chat reply')
    assert.deepEqual(tracked, [])
  })
}

test('the Island shows a normal direct reply without reporting a stale away preview', async (t) => {
  const view = await islandWithTurn(t, { working: { workingChat: 'a' } })
  view.publish()
  completeForIsland(view, 'a', 'Fresh direct reply', 102)
  view.publish()
  assert.equal(view.notice()?.text, 'Fresh direct reply')
  assert.deepEqual(view.tracked, [])
  view.island.dismissNotice()
})

test('the Island stale away preview diagnostic ignores a preview the old roster order would not show', async (t) => {
  const { store, send, finish, publish, tracked } = await islandWithTurn(t, { call: async (method) => method === 'updateBot'
    ? { bot: { id: 'b', rev: 104, status: 'idle', position: 1, completionReplyId: null } } : hostHello })
  send({ type: 'bot', bot: { id: 'b', rev: 102, status: 'working', position: 1, completionReplyId: null } })
  publish()
  finish(103)
  const saved = await store.save(draftOf(store.bots.get('b')!))
  assert.equal(saved.status, 'idle', 'the old status-only path would pick this later bot')
  publish()
  assert.deepEqual(tracked, [])
})

function sendIslandError({ send }: IslandTestStream, author: string, botId: string, id: string, rev: number, reason = 'error') {
  send({ type: 'entry', entry: { id, seq: rev, rev, botId, kind: 'notice', turn: 1, createdAt: rev, updatedAt: rev,
    data: { author, style: 'error', stopReason: reason, text: id } } })
}

function completeForIsland({ send }: IslandTestStream, botId: string, id: string, rev: number, position = 0) {
  send({ type: 'entry', entry: { ...restoredEntry(id, rev, id), botId, data: { final: true, text: id } } })
  send({ type: 'bot', bot: { id: botId, rev: rev + 1, status: 'idle', position, completionReplyId: id } })
}

for (const disposition of ['resumes', 'expires', 'is removed', 'is acknowledged'] as const) {
  test(`an older Island reply ${disposition} across separate updates`, async (t) => {
    const { FINISHED_MS } = await import('@shared/island')
    t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: 1000 })
    const stream = storeWithStream(t)
    const { island, notice, publish, tracked } = await islandWithStores(t, stream.store)
    await stream.connect(100, 1)
    stream.update('a', 100, 'working', null)
    publish()

    completeForIsland(stream, 'a', 'First reply', 101)
    publish()
    const first = notice()
    assert.equal(first?.replyId, 'First reply')
    if (disposition === 'is acknowledged') island.dismissNotice()

    const elapsed = 2000
    t.mock.timers.tick(elapsed)
    stream.update('a', 103, 'working', 'First reply')
    completeForIsland(stream, 'a', 'Second reply', 104)
    publish()
    const second = notice()
    assert.equal(second?.replyId, 'Second reply')

    if (disposition === 'expires') t.mock.timers.tick(FINISHED_MS - elapsed)
    if (disposition === 'is removed') {
      stream.send({ type: 'entry', entry: {
        ...restoredEntry('First reply', 106, ''), data: { removed: true },
      } })
      assert.deepEqual(publish().bots[0]?.removedCompletionIds, ['First reply'])
    }
    island.dismissNotice(second)
    if (disposition === 'resumes') {
      assert.equal(notice(), first, 'OK on the second reply resumes the active notice it preempted')
      island.dismissNotice(second)
      assert.equal(notice(), first, 'a repeated OK on the second reply cannot dismiss the resumed reply')
      t.mock.timers.tick(FINISHED_MS - elapsed - 1)
      assert.equal(notice(), first)
      t.mock.timers.tick(1)
    }
    assert.equal(notice(), null)
    publish()
    assert.equal(notice(), null, 'a later summary cannot revive the old reply')
    assert.deepEqual(tracked, disposition === 'expires' ? [{ event: 'island_queued_reply_expired' }]
      : disposition === 'is removed' ? [{ event: 'island_removed_completion_discarded' }] : [])
  })
}

async function islandWithPendingReply(t: TestContext) {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'] })
  const reply = { ...restoredEntry('older-reply', 99, 'The report'), data: { final: true, text: 'The report' } }
  const reads: DeferredCall<{ entries: Entry[] }>[] = []
  const stream = storeWithStream(t, async (method, body) => {
    if (method !== 'history') return hostHello
    return new Promise<{ entries: Entry[] }>((resolve, reject) => reads.push({ body: body as Record<string, unknown>, reply: resolve, reject }))
  })
  const { store, send, connect, update, drop, nextStream, requests } = stream
  const view = await islandWithStores(t, store)
  await connect(100, 1)
  update('a', 100, 'working', null)
  view.publish()
  assert.equal(update('a', 101, 'idle', reply.id), reply.id)
  const lookup = { botId: 'a', entryId: reply.id, limit: 1 }
  assert.deepEqual(reads.map(({ body }) => body), [lookup])

  const reconnect = async () => {
    drop(new HostError(0, 'Events stream disconnected'))
    await nextTurn()
    const opened = nextStream()
    t.mock.timers.tick(1000)
    const resume = await opened
    assert.deepEqual(requests, [0, 101])
    assert.ok(reply.rev < requests[1]!, 'this reply cannot arrive in the resume replay')
    resume({ type: 'hello', hostId: 'host', rev: 102, catchUp: 2 })
    send({ type: 'icons' })
  }
  return { ...stream, ...view, reply, reads, lookup, reconnect, ids: () => store.completionIdsFor(store.bots.get('a')!) }
}

test('the Island shows a completion repeated in the live tail after a full refetch once', async (t) => {
  const track = t.mock.method(analytics, 'track', () => {})
  let schema = 1
  const stream = storeWithStream(t, async () => ({ ...hostHello, schema }))
  const { store, connect, send, update, requests } = stream
  const { island, notice, publish } = await islandWithStores(t, store)
  const reply = { ...restoredEntry('report', 118, 'The report'), data: { final: true, text: 'The report' } }
  const complete = (rev: number) => {
    send({ type: 'entry', entry: reply })
    update('a', rev, 'idle', reply.id)
  }
  await connect(100, 2)
  send({ type: 'icons' })
  update('a', 100, 'working', null)
  publish()

  schema++
  await connect(120, 3)
  assert.deepEqual(requests, [0, 0], 'the new schema refetches from zero')
  send({ type: 'icons' })
  complete(119)
  publish()
  assert.equal(notice(), null, 'the counted catch-up is quiet')

  complete(119)
  publish()
  assert.deepEqual(notice(), { kind: 'finished', ref: 'stream/a', replyId: reply.id, text: 'The report' })
  island.dismissNotice()
  update('a', 119, 'idle', reply.id)
  update('a', 121, 'idle', reply.id)
  publish()
  assert.equal(notice(), null, 'a repeat or later metadata cannot reopen the banner')

  schema++
  await connect(125, 3)
  send({ type: 'icons' })
  complete(124)
  update('a', 124, 'idle', reply.id)
  publish()
  assert.equal(notice(), null, 'a refetch cannot make an already shown reply new')
  assert.deepEqual(track.mock.calls.map(({ arguments: args }) => args), [[{ event: 'island_replayed_completion_confirmed' }]])
})

for (const [live, name] of [
  [true, 'a live Island completion can reuse a final reply already in the mirror'],
  [false, 'a mark-read overlap must not announce an offline Island completion'],
] as const) {
  test(name, async (t) => {
    t.mock.method(analytics, 'track', () => {})
    const { store, connect, send, requests } = storeWithStream(t)
    const { island, notice, publish } = await islandWithStores(t, store)
    const reply = { ...restoredEntry('early-reply', 100, 'The report'), data: { final: true, text: 'The report' } }
    await connect(100, 3)
    send({ type: 'icons' })
    send({ type: 'bot', bot: { id: 'a', rev: 99, status: 'working', completionReplyId: null, notify: false } })
    send({ type: 'entry', entry: reply })
    publish()

    // At 101 the Host either marked the reply read (live finish) or finished (offline finish).
    // At 102 the other action runs after subscribe; only the live publication marks the otherwise identical row.
    await connect(102, 2)
    assert.deepEqual(requests, [0, 100], 'the final reply was saved before this subscription')
    send({ type: 'icons' })
    const completed = { type: 'bot', completionPublished: false, bot: { id: 'a', rev: 102, status: 'idle', completionReplyId: reply.id, unread: 0, notify: false } }
    send(completed)
    publish()
    assert.equal(notice(), null, 'catch-up alone is quiet')

    send({ ...completed, completionPublished: live })
    publish()
    const announced = notice()?.replyId ?? null
    island.dismissNotice()
    send({ ...completed, completionPublished: live })
    send({ ...completed, bot: { ...completed.bot, rev: 103 } })
    publish()
    assert.equal(notice(), null, 'the overlap and later metadata do not announce twice')
    assert.equal(announced, live ? reply.id : null)
  })
}

test('published live completions keep their order behind a newer catch-up bot row', async (t) => {
  const { store, connect, send } = storeWithStream(t)
  const bot = (rev: number, completionReplyId: string | null, completionPublished: boolean) =>
    ({ type: 'bot', completionPublished, bot: { id: 'a', rev, status: 'idle', completionReplyId } })
  const ids = () => store.completionIdsFor(store.bots.get('a')!)
  await connect(100, 1)
  send(bot(100, null, false))
  await connect(106, 4)
  send({ type: 'icons' })
  for (const [id, rev] of [['first', 101], ['second', 103]] as const) {
    send({ type: 'entry', entry: { ...restoredEntry(id, rev, id), data: { final: true, text: id } } })
  }
  const latest = bot(106, 'second', false)
  send(latest)
  assert.deepEqual(ids(), [])

  const first = bot(102, 'first', true)
  const second = bot(104, 'second', true)
  send(first)
  send(second)
  send(latest)
  assert.deepEqual(ids(), ['first', 'second'])
  assert.equal(store.bots.get('a')!.rev, 106, 'the live notifications do not rewind the roster')
  store.consumeCompletion('a', 'first')
  store.consumeCompletion('a', 'second')
  send(first)
  send(second)
  assert.deepEqual(ids(), [], 'repeated publications do not reopen delivered notices')
})

test('an ordinary live Island hide releases only the omitted bot’s forwarded completion', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'] })
  const track = t.mock.method(analytics, 'track', () => {})
  const history: HostTransport['call'] = async (method, params) => {
    if (method !== 'history') return hostHello
    const { botId, entryId } = params as { botId: string; entryId: string }
    return { entries: [{ ...restoredEntry(entryId, 90, entryId), botId, data: { final: true, text: entryId } }] }
  }
  const { store, connect, send } = storeWithStream(t, history)
  const other = storeWithStream(t, history, 'other')
  const { island, notice, publish, deliver } = await islandWithStores(t, store, other.store)
  const row = (id: string, rev: number, completionReplyId: string | null, hidden = false) =>
    ({ type: 'bot', completionPublished: !!completionReplyId, bot: { id, rev, completionReplyId, hidden } })
  await connect(100, 2)
  send(row('a', 99, null))
  send(row('b', 100, null))
  await other.connect(100, 1, 'other-host')
  other.send(row('a', 100, null))
  publish()

  send(row('b', 101, 'another report'))
  other.send(row('a', 101, 'report'))
  await nextTurn()
  publish()
  island.dismissNotice()
  island.dismissNotice()

  send(row('a', 102, 'report'))
  await nextTurn()
  publish()
  assert.equal(notice()?.ref, 'stream/a')
  assert.equal(store.completionEntry('a', 'report')?.data.text, 'report')
  assert.deepEqual(store.allEntries('a'), [], 'the reply bytes are held only for the banner')

  send(row('a', 103, null, true))
  const retracted = () => store.retractedCompletionIdsFor('a', 'hidden')
  assert.deepEqual(retracted(), ['report'])
  const unavailable = t.mock.method(window.codync.island, 'setSummary', () => { throw new Error('IPC unavailable') })
  assert.throws(() => publish(), /IPC unavailable/)
  assert.deepEqual(retracted(), ['report'], 'an unsuccessful send does not acknowledge the retraction')
  assert.equal(notice()?.ref, 'stream/a')
  unavailable.mock.restore()

  const summary = publish('held')
  assert.ok(!summary.bots.some(({ ref }) => ref === 'stream/a'), 'the hidden row is not forwarded')
  assert.deepEqual(retracted(), [], 'forwarding the omission releases the retained completion')
  assert.equal(notice()?.ref, 'stream/a', 'acknowledgement does not wait for the Island renderer')
  assert.equal(store.completionEntry('b', 'another report')?.data.text, 'another report')
  assert.equal(other.store.completionEntry('a', 'report')?.data.text, 'report', 'the same bot and reply on another host are untouched')
  deliver(summary)
  assert.equal(notice(), null, 'the omission dismisses the active banner without a replacement')
  assert.deepEqual(track.mock.calls, [], 'an ordinary live hide is not a stale buffered hide')
})

async function islandAnalyticsDuringRestart(t: TestContext, tracked: AnalyticsEvent[], reconnectInFlight: boolean) {
  const { HostController } = await import('../../main/host-controller.ts')
  const { track } = await import('../../main/analytics.ts')
  const host = new HostController()
  host.state = { kind: 'running' }
  host.local = { computerId: 'local', baseURL: 'http://127.0.0.1:19222', token: 'local-token' }
  let reachable = false
  let rejectCall!: (error: Error) => void
  const received: unknown[] = []
  const rpc = t.mock.method(globalThis, 'fetch', async (url: RequestInfo | URL, init?: RequestInit) => {
    if (!reachable) return new Promise<Response>((_resolve, reject) => { rejectCall = reject })
    received.push([url, JSON.parse(String(init?.body)), new Headers(init?.headers).get('Authorization')])
    return Response.json({})
  })
  t.mock.method(window.codync.island, 'track', (event: AnalyticsEvent) => {
    tracked.push(event)
    track(host, event)
  })
  const recover = () => {
    reachable = true
    host.emit('change')
  }
  return async () => {
    assert.equal(rpc.mock.callCount(), 1, 'the old local host has one outstanding request')
    if (reconnectInFlight) {
      recover()
      assert.equal(rpc.mock.callCount(), 1, 'the recovery poll does not start a concurrent request')
    }
    rejectCall(new Error('local Host restarted'))
    await nextTurn()
    if (!reconnectInFlight) {
      assert.deepEqual(received, [])
      recover()
      await nextTurn()
    }
    const body = JSON.parse(String(rpc.mock.calls[0]?.arguments[1]?.body))
    assert.deepEqual(received, [[
      `${host.local?.baseURL}/api/track`, {
        event: 'island_buffered_hide_completion_discarded', app: 'desktop', report: body.report,
      }, 'Bearer local-token',
    ]], 'the local host receives the same content-free report on recovery without a second Island event')
  }
}

for (const [delivery, senderCount, islandCount] of [
  ['pending', 1, 0],
  ['already forwarded', 0, 1],
  ['reconnect before RPC rejects', 0, 1],
  ['dismissed', 0, 0],
  ['expired', 0, 0],
  ['mixed', 1, 0],
  ['two hides', 0, 2],
  ['queued', 0, 1],
  ['expired queued', 0, 0],
  ['preempted', 0, 1],
] as const) {
  test(`a buffered Island hide clears a pre-hide completion (${delivery}) without rewinding the roster`, async (t) => {
    const { FINISHED_MS } = await import('@shared/island')
    t.mock.timers.enable({ apis: ['Date', 'setTimeout'] })
    const track = t.mock.method(analytics, 'track', (_event: AnalyticsEvent) => {})
    const discardEvent = { event: 'island_buffered_hide_completion_discarded' }
    const hiddenEvents = (events: AnalyticsEvent[]) => events.filter(({ event }) => event === discardEvent.event)
    const senderEvents = () => hiddenEvents(track.mock.calls.map(({ arguments: [event] }) => event))
    const { store, connect, send } = storeWithStream(t)
    const other = storeWithStream(t, undefined, 'other')
    const { island, notice, publish, deliver, tracked } = await islandWithStores(t, store, other.store)
    const retry = delivery === 'already forwarded' || delivery === 'reconnect before RPC rejects'
    const recover = retry ? await islandAnalyticsDuringRestart(t, tracked, delivery === 'reconnect before RPC rejects') : null
    const row = (rev: number, completionReplyId: string | null, completionPublished = false, hidden = false, id = 'a') =>
      ({ type: 'bot', completionPublished, bot: { id, rev, completionReplyId, hidden, name: `At ${rev}` } })
    const reply = (id: string, rev: number, botId = 'a') =>
      ({ type: 'entry', entry: { ...restoredEntry(id, rev, id), botId, data: { final: true, text: id } } })
    const first = 'before hide'
    const second = 'also before hide'
    const secondBot = delivery === 'two hides' ? 'b' : 'a'
    await other.connect(200, 1, 'other-host')
    other.update('a', 200, 'working', null)
    await connect(100, 1)
    send(row(100, null))
    publish()
    other.send(reply('before hide', 201))
    other.send(row(202, 'before hide', true))

    await connect(108, secondBot === 'b' ? 5 : 4)
    send({ type: 'icons' })
    send(reply(first, 101))
    send(reply(second, 103, secondBot))
    if (secondBot === 'b') send(row(107, second, false, false, secondBot))
    const shown = row(108, secondBot === 'b' ? first : second)
    send(shown)
    publish()
    assert.equal(notice()?.ref, 'other/a', 'catch-up alone does not announce the pre-hide reply')
    if (delivery !== 'pending') island.dismissNotice()

    send(row(101, null, false, true))
    assert.deepEqual(senderEvents(), [], 'a buffered hide with no pending reply is not counted')
    const completed = row(102, first, true)
    const hidden = row(106, null, false, true)
    const forwardFirst = delivery === 'mixed' || delivery === 'preempted'
    const forwardBoth = retry || delivery === 'dismissed' || delivery === 'two hides'
      || delivery === 'queued' || delivery === 'expired queued'
    send(completed)
    if (forwardFirst) {
      publish()
      assert.equal(notice()?.replyId, first)
    }
    if (delivery !== 'preempted') send(row(104, second, true, false, secondBot))
    if (forwardBoth) {
      publish()
      assert.equal(notice()?.replyId, second)
    }
    if (delivery === 'dismissed') {
      for (const id of [second, first]) {
        assert.equal(notice()?.replyId, id)
        island.dismissNotice()
        assert.ok(store.completionEntry('a', id), 'OK cleared the Island, not the Desktop’s retained reply')
      }
      assert.equal(notice(), null)
    }
    if (delivery === 'expired') t.mock.timers.tick(FINISHED_MS)
    const newerActive = delivery === 'queued' || delivery === 'expired queued' || delivery === 'preempted'
    if (newerActive) {
      t.mock.timers.tick(1)
      other.send(reply(second, 203))
      other.send(row(204, second, true))
      publish()
      assert.equal(notice()?.ref, 'other/a', 'another Host’s finish replaced the active notice')
      assert.ok(store.completionEntry('a', first), 'the Desktop still holds the older forwarded completion')
    }
    if (secondBot === 'b') send(row(105, null, false, true, secondBot))
    send(hidden)
    send(hidden)
    send(shown)
    send(completed)
    assert.equal(store.bots.get('a')?.rev, 108)
    assert.equal(store.bots.get('a')?.hidden, false)
    assert.equal(store.bots.get('a')?.name, 'At 108')
    const summary = publish('held')
    assert.deepEqual(summary.bots.find(({ ref }) => ref === 'stream/a')?.hiddenCompletionIds,
      forwardBoth && secondBot === 'a' ? [first, second] : forwardBoth || forwardFirst ? [first] : undefined)
    if (secondBot === 'b') assert.deepEqual(summary.bots.find(({ ref }) => ref === 'stream/b')?.hiddenCompletionIds, [second])
    assert.deepEqual(store.retractedCompletionIdsFor('a', 'hidden'), [])
    assert.deepEqual(senderEvents(), Array.from({ length: senderCount }, () => discardEvent), 'only canceled pending replies count at the sender')
    assert.deepEqual(hiddenEvents(tracked), [], 'forwarding the retraction is not evidence the Island removed a notice')
    if (delivery === 'expired queued') t.mock.timers.tick(FINISHED_MS - 1)
    deliver(summary)
    assert.equal(notice()?.ref, delivery === 'pending' || newerActive ? 'other/a' : undefined)
    const countedByIsland = Array.from({ length: islandCount }, () => discardEvent)
    assert.deepEqual(hiddenEvents(tracked), countedByIsland, 'one content-free event per effective retraction, even for two notices')
    await recover?.()
    deliver(summary)
    island.dismissNotice()
    assert.equal(notice(), null, 'the hidden replies cannot return from the queue')

    send(reply('after show', 109))
    send(row(110, 'after show', true))
    send(row(107, null, false, true))
    publish()
    assert.equal(notice()?.replyId, 'after show', 'a stale hide cannot retract the newer post-show reply')
    assert.equal(store.bots.get('a')?.rev, 110)
    island.dismissNotice()
    send(row(111, 'after show'))
    publish()
    assert.equal(notice(), null, 'later metadata does not reopen the banner')
    assert.equal(senderEvents().length, senderCount)
    assert.deepEqual(hiddenEvents(tracked), countedByIsland, 'duplicate and no-op hides are not counted')
  })
}

for (const mode of ['confirmed', 'metadata only', 'replaced', 'removed', 'hidden', 'other bot', 'other host'] as const) {
  test(`explicit Island replay analytics: ${mode}`, async (t) => {
    t.mock.timers.enable({ apis: ['Date', 'setTimeout'] })
    const tracked: AnalyticsEvent[] = []
    t.mock.method(analytics, 'track', (event: AnalyticsEvent) => { tracked.push(event) })
    const replayCount = () => tracked.filter(({ event }) => event === 'island_replayed_completion_confirmed').length
    const stream = storeWithStream(t)
    const { store, connect, send, requests } = stream
    const other = storeWithStream(t, undefined, 'other')
    const { island, notice, publish } = await islandWithStores(t, store, other.store)
    const final = (id: string, rev: number, botId = 'a') =>
      ({ type: 'entry', entry: { ...restoredEntry(id, rev, id), botId, data: { final: true, text: id } } })
    const row = (rev: number, completionReplyId: string | null, completionPublished = false, id = 'a', hidden = false) =>
      ({ type: 'bot', completionPublished, bot: { id, rev, completionReplyId, hidden, unread: 0, name: `At ${rev}` } })
    await connect(100, 1)
    send(row(100, null))
    await other.connect(100, 1, 'other-host')
    other.send(row(100, null))
    publish()

    const replay = final('report', 101, mode === 'other bot' ? 'b' : 'a')
    const snapshot = row(106, mode === 'replaced' ? 'replacement' : 'report', false, replay.entry.botId)
    await connect(106, 3)
    assert.deepEqual(requests, [0, 100])
    send({ type: 'icons' })
    send(replay)
    send(snapshot)
    publish()
    assert.equal(notice(), null)
    assert.equal(replayCount(), 0, 'a catch-up snapshot is not a confirmation')

    const live = row(102, 'report', mode !== 'metadata only')
    const target = mode === 'other host' ? other : stream
    if (mode === 'other bot' || mode === 'other host') target.send(final('report', 101))
    target.send(live)
    if (mode === 'removed') send({ ...replay, entry: { ...replay.entry, rev: 107, data: { removed: true } } })
    if (mode === 'hidden') send(row(104, null, false, 'a', true))
    publish()
    const announced = mode !== 'metadata only' && mode !== 'removed' && mode !== 'hidden'
    assert.equal(notice()?.replyId ?? null, announced ? 'report' : null)
    if (mode === 'confirmed' || mode === 'hidden') assert.equal(store.bots.get('a')?.rev, 106)
    assert.equal(replayCount(), mode === 'confirmed' ? 1 : 0)
    island.dismissNotice()
    target.send(live)
    target.send(row(108, 'report'))
    publish()
    assert.equal(notice(), null)
    assert.equal(replayCount(), mode === 'confirmed' ? 1 : 0, 'duplicate events and later settings cannot increment the count')
  })
}

for (const result of ['interrupted', 'late'] as const) {
  test(`a live Island completion behind the cursor retries after catch-up if the lookup is ${result}`, { timeout: 5000 }, async (t) => {
    const { store, island, notice, publish, connect, update, reply, reads, lookup, reconnect, ids, tracked } = await islandWithPendingReply(t)
    if (result === 'interrupted') reads[0]!.reject(new HostError(0, 'History request disconnected'))
    await reconnect()
    if (result === 'late') reads[0]!.reply({ entries: [{ ...reply, data: { ...reply.data, text: 'Stale text' } }] })
    await nextTurn()
    assert.equal(reads.length, 1, 'wait for all catch-up rows to check that the bot and reply are still eligible')
    assert.deepEqual(ids(), [reply.id])
    assert.equal(store.completionEntry('a', reply.id), undefined, 'an answer from the lost stream is not used')
    publish()
    assert.equal(notice(), null)

    assert.equal(update('a', 102, 'working', null), reply.id)
    assert.deepEqual(reads.map(({ body }) => body), [lookup, lookup])
    reads[1]!.reply({ entries: [reply] })
    await nextTurn()
    await connect(102, 0)
    assert.equal(reads.length, 2, 'another stream does not re-read a reply already fetched')
    publish()
    assert.equal(notice()?.text, 'The report')
    assert.deepEqual(store.allEntries('a'), [])
    assert.deepEqual(ids(), [], 'only a summary that contains the reply consumes it')
    island.dismissNotice()
    assert.equal(update('a', 103, 'idle', reply.id), null)
    publish()
    assert.equal(notice(), null, 'metadata after another reconnect does not reopen the banner')
    assert.equal(reads.length, 2)
    assert.deepEqual(tracked, [], 'a routine delayed completion and its exact history lookup are not a stale preview')
  })
}

test('an exact Island lookup with no match cannot substitute another reply or poll the stream', { timeout: 5000 }, async (t) => {
  const { FINISHED_MS } = await import('@shared/island')
  const { store, notice, publish, connect, update, reply, reads, lookup, reconnect, ids } = await islandWithPendingReply(t)
  reads[0]!.reply({ entries: [{ ...reply, id: 'other-reply' }] })
  await nextTurn()
  assert.equal(store.completionEntry('a', reply.id), undefined)
  await reconnect()
  update('a', 102, 'idle', reply.id)
  assert.deepEqual(reads.map(({ body }) => body), [lookup, lookup])
  reads[1]!.reply({ entries: [] })
  await nextTurn()
  update('a', 103, 'idle', reply.id)
  publish()
  assert.equal(notice(), null)
  assert.deepEqual(ids(), [reply.id], 'the original reply stays pending until expiry')
  assert.equal(reads.length, 2, 'even newer metadata does not repeat the lookup on this stream')

  t.mock.timers.tick(FINISHED_MS - 1000)
  await connect(103, 0)
  assert.deepEqual(ids(), [])
  assert.equal(reads.length, 2, 'reconnecting cannot extend the original notice window')
})

test('a live Island completion does not fetch again if replay brings its reply', { timeout: 5000 }, async (t) => {
  const { send, reply, reads, notice, publish, reconnect } = await islandWithPendingReply(t)
  await reconnect()
  send({ type: 'entry', entry: { ...reply, rev: 102, updatedAt: 102 } })
  assert.equal(reads.length, 1, 'the revised reply arrived during catch-up')
  publish()
  assert.equal(notice()?.text, 'The report')
})

for (const change of ['hidden', 'deleted'] as const) {
  test(`a live Island completion does not retry if replay marks the bot as ${change}`, { timeout: 5000 }, async (t) => {
    const { store, send, reply, reads, notice, publish, reconnect } = await islandWithPendingReply(t)
    await reconnect()
    send({ type: 'bot', bot: { id: 'a', rev: 102, [change]: true, completionReplyId: reply.id } })
    assert.equal(reads.length, 1)
    reads[0]!.reply({ entries: [reply] })
    await nextTurn()
    assert.equal(store.completionEntry('a', reply.id), undefined)
    publish()
    assert.equal(notice(), null)
  })
}

for (const reason of ['expiry', 'rollback', 'full refetch', 'host swap', 'hide', 'delete'] as const) {
  test(`an undelivered Island completion is retired by ${reason}`, { timeout: 5000 }, async (t) => {
    const { FINISHED_MS } = await import('@shared/island')
    t.mock.timers.enable({ apis: ['Date', 'setTimeout'] })
    let schema = 1
    const reads: ((result: { entries: Entry[] }) => void)[] = []
    const { store, connect, update, send, requests } = storeWithStream(t, async (method) => {
      if (method !== 'history') return { ...hostHello, schema }
      return new Promise((resolve) => reads.push(resolve))
    }, `island-${reason}`)
    const reply = { ...restoredEntry('reply', 9, 'Earlier reply'), data: { final: true, text: 'Earlier reply' } }
    await connect(10, 1)
    update('a', 10, 'working', null)
    assert.equal(update('a', 11, 'idle', reply.id), reply.id)

    if (reason === 'expiry') {
      t.mock.timers.tick(FINISHED_MS)
    } else if (reason === 'delete') {
      send({ type: 'bot', bot: { id: 'a', rev: 12, deleted: true } })
    } else if (reason === 'hide') {
      send({ type: 'bot', bot: { id: 'a', rev: 12, hidden: true, completionReplyId: reply.id } })
    } else {
      if (reason === 'full refetch') schema++
      if (reason === 'rollback') {
        await connect(10, 0)
        await nextTurn()
        assert.deepEqual(requests, [0, 11, 0])
        send({ type: 'hello', hostId: 'host', rev: 10, catchUp: 1 })
      } else {
        await connect(12, 1, reason === 'host swap' ? 'replacement' : 'host')
      }
      assert.equal(update('a', reason === 'rollback' ? 10 : 12, 'idle', reply.id), null)
    }
    assert.equal(reads.length, 1, 'retiring the original reply cannot start a new history request')
    reads[0]!({ entries: [reply] })
    await nextTurn()
    assert.equal(store.completionEntry('a', reply.id), undefined, 'a late history answer cannot revive the reply')
    assert.equal(update('a', 13, 'idle', reason === 'delete' ? null : reply.id), null)
  })
}

test('two live failures in different rooms reach the same member’s Island update', async (t) => {
  const stream = storeWithStream(t)
  const { store, connect, send } = stream
  const { island, notice, publish } = await islandWithStores(t, store)
  await connect(100, 3)
  send({ type: 'bot', bot: { id: 'member', status: 'idle', rev: 90 } })
  for (const [id, rev] of [['first-room', 91], ['second-room', 92]] as const) {
    send({ type: 'bot', bot: { id, rev, kind: 'group', members: ['member'] } })
  }
  publish()
  const fail = (botId: string, id: string, rev: number, reason = 'error') =>
    sendIslandError(stream, 'member', botId, id, rev, reason)
  fail('first-room', 'first failure', 101)
  fail('second-room', 'second failure', 102, 'start_failed')
  publish()

  assert.equal(notice()?.roomRef, 'stream/second-room')
  assert.equal(notice()?.text, 'second failure')
  island.dismissNotice()
  assert.equal(notice()?.roomRef, 'stream/first-room')
  assert.equal(notice()?.text, 'first failure')
  island.dismissNotice()
  assert.equal(notice(), null)
  assert.deepEqual(store.roomFailuresFor('member'), [], 'publishing consumes both failure entries')

  fail('first-room', 'first failure', 103)
  publish()
  assert.equal(notice(), null, 'a new revision of the same error does not reopen its banner')

  fail('first-room', 'hidden failure', 104)
  fail('second-room', 'remaining failure', 105)
  send({ type: 'bot', bot: { id: 'first-room', rev: 106, kind: 'group', members: ['member'], hidden: true } })
  publish()
  assert.equal(notice()?.text, 'remaining failure')
  island.dismissNotice()
  assert.equal(notice(), null, 'the hidden room has no queued banner')
  send({ type: 'bot', bot: { id: 'first-room', rev: 107, kind: 'group', members: ['member'] } })
  publish()
  assert.equal(notice(), null, 'showing the room again does not bring back its error')

  fail('second-room', 'another failure', 108)
  publish()
  assert.equal(notice()?.text, 'another failure')
  send({ type: 'bot', bot: { id: 'member', rev: 109, deleted: true } })
  publish()
  assert.equal(notice(), null, 'removing the member clears its current banner')
})

for (const roomState of ['visible', 'hidden', 'deleted'] as const) {
  test(`a later Island completion preempts an active room failure with a ${roomState} target`, async (t) => {
    const { FINISHED_MS } = await import('@shared/island')
    t.mock.timers.enable({ apis: ['Date', 'setTimeout'] })
    const stream = storeWithStream(t, undefined, roomState)
    const { store, connect, send } = stream
    const { island, notice, opened, publish } = await islandWithStores(t, store)
    const room = { id: 'room', kind: 'group', members: ['member'] }
    await connect(100, 2)
    send({ type: 'bot', bot: { id: 'member', status: 'idle', completionReplyId: null, rev: 99 } })
    send({ type: 'bot', bot: { ...room, rev: 100 } })
    publish()

    sendIslandError(stream, 'member', 'room', 'Room failed', 101)
    publish()
    const active = notice()
    assert.ok(active)
    assert.equal(active.roomRef, `${roomState}/room`)
    assert.equal(island.mode, 'failed')
    assert.deepEqual(store.roomFailuresFor('member'), [], 'the store already handed off the active failure')

    completeForIsland(stream, 'member', 'Direct reply', 102)
    publish()
    const completion = notice()
    assert.equal(completion?.text, 'Direct reply')
    assert.equal(island.mode, 'finished')
    t.mock.timers.tick(FINISHED_MS - 1)
    if (roomState !== 'visible') {
      send({ type: 'bot', bot: { ...room, rev: 104, [roomState]: true } })
    } else {
      sendIslandError(stream, 'member', 'room', 'Room failed', 104)
    }
    publish()
    if (roomState !== 'visible') send({ type: 'bot', bot: { ...room, rev: 105 } })
    publish()
    assert.equal(notice(), completion, 'another summary does not replace or restart the completion')
    t.mock.timers.tick(1)

    if (roomState === 'visible') {
      assert.deepEqual(notice(), active, 'the unacknowledged room failure returns after the completion')
      assert.equal(island.mode, 'failed')
      island.openNotice(notice()!)
      assert.deepEqual(opened, [`${roomState}/room`])
      assert.equal(notice(), null, 'opening the room acknowledges exactly one card')
    } else {
      assert.equal(notice(), null, 'an unavailable room loses its queued card')
      island.openNotice(active)
      assert.deepEqual(opened, [])
    }
    publish()
    assert.equal(notice(), null, 'publishing again does not bring the error back')
  })
}

for (const order of [['alpha', 'beta'], ['beta', 'alpha']]) {
  test(`Island notices from one Host follow revisions with roster ${order.join(', ')}`, async (t) => {
    const stream = storeWithStream(t, undefined, order[0])
    const { store, connect, send } = stream
    const { app, island, notice, publish } = await islandWithStores(t, store)
    await connect(100, 3)
    for (const [position, id] of order.entries()) {
      send({ type: 'bot', bot: { id, status: 'idle', completionReplyId: null, position, rev: 98 + position } })
    }
    send({ type: 'bot', bot: { id: 'room', kind: 'group', members: ['alpha'], rev: 100 } })
    publish()

    sendIslandError(stream, 'alpha', 'room', 'First: alpha room error', 101)
    completeForIsland(stream, 'beta', 'Second: beta reply', 102, order.indexOf('beta'))
    completeForIsland(stream, 'alpha', 'Third: alpha reply', 104, order.indexOf('alpha'))
    assert.deepEqual(app.roster.filter(({ bot }) => bot.kind !== 'group').map(({ bot }) => bot.id), order)
    publish()

    assert.equal(notice()?.text, 'Third: alpha reply')
    island.dismissNotice()
    assert.equal(notice()?.text, 'Second: beta reply')
    island.dismissNotice()
    assert.equal(notice()?.text, 'First: alpha room error')
    assert.equal(notice()?.roomRef, `${order[0]}/room`)
    island.dismissNotice()
    publish()
    assert.equal(notice(), null)
  })
}

for (const [errorRev, behavior] of [
  [105, 'uses its entry revision to outrank an older reply'],
  [102, 'uses its entry revision rather than the newer bot revision'],
  [null, 'without an entry keeps its roster slot'],
] as const) {
  test(`a coalesced Island direct failure ${behavior}`, async (t) => {
    const stream = storeWithStream(t)
    const { store, connect, send } = stream
    const { island, notice, publish } = await islandWithStores(t, store)
    await connect(100, 3)
    send({ type: 'bot', bot: { id: 'alpha', rev: 98, status: 'working', position: 0 } })
    send({ type: 'bot', bot: { id: 'beta', rev: 99, status: 'working', position: 1 } })
    send({ type: 'bot', bot: { id: 'room', rev: 100, kind: 'group', members: ['alpha'] } })
    publish()

    sendIslandError(stream, 'alpha', 'room', 'Alpha room error', 101)
    const betaReplyRev = 103
    const failureFirst = errorRev !== null && errorRev > betaReplyRev
    const failDirect = (rev: number) => sendIslandError(stream, 'alpha', 'alpha', 'Alpha direct error', rev)
    if (errorRev !== null && !failureFirst) failDirect(errorRev)
    completeForIsland(stream, 'beta', 'Beta reply', betaReplyRev, 1)
    if (failureFirst) failDirect(errorRev)
    send({ type: 'bot', bot: { id: 'alpha', rev: 106, status: 'failed', position: 0 } })
    publish()

    const shown = () => {
      const current = notice()
      return current && [current.kind, current.ref, current.text]
    }
    const failure = ['failed', 'stream/alpha', errorRev === null ? null : 'Alpha direct error']
    const completion = ['finished', 'stream/beta', 'Beta reply']
    assert.deepEqual(shown(), failureFirst ? failure : completion)
    island.dismissNotice()
    assert.deepEqual(shown(), failureFirst ? completion : failure)
    island.dismissNotice()
    assert.equal(notice()?.roomRef, 'stream/room')
    island.dismissNotice()
    assert.equal(notice(), null)
  })
}

test('an Island direct failure survives the next turn starting before publication', async (t) => {
  const stream = storeWithStream(t)
  const { store, connect, send } = stream
  const { island, notice, publish } = await islandWithStores(t, store)
  const track = t.mock.method(analytics, 'track', () => {})
  const alpha = { id: 'alpha', completionReplyId: null }
  await connect(100, 1)
  send({ type: 'bot', bot: { ...alpha, rev: 100, status: 'working', workingChat: 'alpha', startedAt: 100 } })
  publish()

  sendIslandError(stream, 'alpha', 'alpha', 'First turn failed', 101)
  send({ type: 'bot', bot: { ...alpha, rev: 102, status: 'failed' } })
  assert.equal(track.mock.callCount(), 0, 'a failure alone is not a takeover')
  const next = { ...alpha, rev: 103, status: 'working', workingChat: 'alpha', startedAt: 103 }
  send({ type: 'bot', bot: next })
  assert.deepEqual(track.mock.calls.map(({ arguments: args }) => args), [[{ event: 'island_direct_failure_retained' }]])
  send({ type: 'bot', bot: next })
  send({ type: 'bot', bot: { ...next, rev: 104 } })
  publish()

  assert.deepEqual(notice(), { kind: 'failed', ref: 'stream/alpha', entryId: 'First turn failed', text: 'First turn failed' })
  assert.equal(island.summary.bots[0]?.chat, 'working')
  island.dismissNotice()
  publish()
  assert.equal(notice(), null, 'the failure is handed off once')
  assert.equal(track.mock.callCount(), 1, 'updates and publication do not count it again')
})

for (const placement of ['unpublished', 'visible', 'queued'] as const) {
  test(`Island rewind drops ${placement} direct failures`, async (t) => {
    const stream = storeWithStream(t)
    const { store, connect, send } = stream
    const { island, notice, publish, tracked } = await islandWithStores(t, store)
    const track = t.mock.method(analytics, 'track', () => {})
    await connect(100, 2)
    send({ type: 'bot', bot: { id: 'beta', rev: 99, status: 'working', position: 1, completionReplyId: null } })
    send({ type: 'bot', bot: { id: 'alpha', rev: 100, status: 'working', startedAt: 100, completionReplyId: null } })
    publish()

    sendIslandError(stream, 'alpha', 'alpha', 'rewound-error', 101)
    send({ type: 'bot', bot: { id: 'alpha', rev: 102, status: 'failed', completionReplyId: null } })
    if (placement === 'queued') completeForIsland(stream, 'beta', 'other-reply', 103, 1)
    if (placement !== 'unpublished') {
      publish()
      assert.equal(notice()?.text, placement === 'queued' ? 'other-reply' : 'rewound-error')
    }

    const failure = store.allEntries('alpha').find(({ id }) => id === 'rewound-error')
    assert.ok(failure)
    send({ type: 'entry', entry: { ...failure, rev: 105, updatedAt: 105, data: { ...failure.data, removed: true, rewound: true } } })
    send({ type: 'bot', bot: { id: 'alpha', rev: 106, status: 'working', startedAt: 106, completionReplyId: null } })
    publish()
    if (placement === 'queued') {
      assert.equal(notice()?.text, 'other-reply')
      island.dismissNotice()
    }
    assert.equal(notice(), null, 'the rewound failure must not appear again')
    assert.deepEqual([...tracked, ...track.mock.calls.flatMap(({ arguments: args }) => args)],
      [{ event: 'island_removed_direct_failure_discarded' }])

    sendIslandError(stream, 'alpha', 'alpha', 'new-error', 107)
    send({ type: 'bot', bot: { id: 'alpha', rev: 108, status: 'failed', completionReplyId: null } })
    publish()
    assert.equal(notice()?.text, 'new-error')
  })
}

for (const scenario of ['published failure', 'catch-up start', 'room start', 'waiting state', 'room failure'] as const) {
  test(`the Island does not count a retained direct failure for a ${scenario}`, async (t) => {
    const stream = storeWithStream(t)
    const { store, connect, send } = stream
    const { publish } = await islandWithStores(t, store)
    const track = t.mock.method(analytics, 'track', () => {})
    const alpha = { id: 'alpha', completionReplyId: null }
    await connect(100, 2)
    send({ type: 'bot', bot: { id: 'room', rev: 99, kind: 'group', members: ['alpha'] } })
    send({ type: 'bot', bot: { ...alpha, rev: 100, status: 'working', workingChat: 'alpha', startedAt: 100 } })
    publish()

    sendIslandError(stream, 'alpha', scenario === 'room failure' ? 'room' : 'alpha', 'First turn failed', 101)
    send({ type: 'bot', bot: { ...alpha, rev: 102, status: 'failed' } })
    if (scenario === 'published failure') publish()
    if (scenario === 'catch-up start') await connect(103, 1)
    assert.equal(store.directFailuresFor('alpha').length, scenario === 'room failure' || scenario === 'published failure' ? 0 : 1)
    if (scenario === 'room failure') assert.equal(store.roomFailuresFor('alpha').length, 1)

    const next = scenario === 'waiting state' ? { status: 'needsYou' }
      : { status: 'working', workingChat: scenario === 'room start' ? 'room' : 'alpha', startedAt: 103 }
    send({ type: 'bot', bot: { ...alpha, rev: 103, ...next } })
    publish()
    assert.equal(track.mock.callCount(), 0)
  })
}

test('an ahead-of-stream settings reply does not take the revision or text of an Island direct failure', async (t) => {
  const stream = storeWithStream(t, async (method) => method === 'setProjectSettings'
    ? { bot: { id: 'alpha', rev: 106, status: 'failed', position: 0, completionReplyId: null } } : hostHello)
  const { store, connect, send } = stream
  const { island, notice, publish } = await islandWithStores(t, store)
  await connect(100, 2)
  send({ type: 'bot', bot: { id: 'alpha', rev: 99, status: 'working', position: 0, completionReplyId: null } })
  send({ type: 'bot', bot: { id: 'beta', rev: 100, status: 'working', position: 1, completionReplyId: null } })
  publish()

  store.setProjectSettings(store.bots.get('alpha')!, true)
  await nextTurn()
  assert.equal(store.bots.get('alpha')?.rev, 106)
  assert.equal(store.bots.get('alpha')?.status, 'failed')
  completeForIsland(stream, 'beta', 'Beta reply', 101, 1)
  sendIslandError(stream, 'alpha', 'alpha', 'Alpha direct error', 103)
  send({ type: 'bot', bot: { id: 'alpha', rev: 104, status: 'failed', position: 0, completionReplyId: null } })
  publish()

  assert.deepEqual(notice(), { kind: 'failed', ref: 'stream/alpha', entryId: 'Alpha direct error', text: 'Alpha direct error' })
  assert.equal(island.summary.bots.find(({ ref }) => ref === 'stream/alpha')?.errorRev, 103)
  island.dismissNotice()
  assert.deepEqual(notice(), { kind: 'finished', ref: 'stream/beta', replyId: 'Beta reply', text: 'Beta reply' })
  island.dismissNotice()
  assert.equal(notice(), null)
})

test('publishing Island settings snapshots neither ends the streamed turn early nor clears its captured error', async (t) => {
  const alpha = { id: 'alpha', completionReplyId: null }
  let settings = { ...alpha, rev: 104, status: 'failed' }
  const stream = storeWithStream(t, async (method) => method === 'setProjectSettings' ? { bot: settings } : hostHello)
  const { store, connect, send } = stream
  const { notice, publish } = await islandWithStores(t, store)
  const showSettings = async (status: string, rev: number) => {
    settings = { ...alpha, rev, status }
    store.setProjectSettings(store.bots.get('alpha')!, true)
    await nextTurn()
    assert.equal(store.bots.get('alpha')?.status, status)
    publish()
    assert.equal(notice(), null, 'settings do not end the Island turn')
  }
  await connect(100, 1)
  send({ type: 'bot', bot: { ...alpha, rev: 100, status: 'working' } })
  publish()

  await showSettings('failed', 104)
  sendIslandError(stream, 'alpha', 'alpha', 'Alpha direct error', 101)
  publish()
  assert.equal(notice(), null, 'the terminal entry waits for the streamed failed row')
  await showSettings('idle', 105)
  send({ type: 'bot', bot: { ...alpha, rev: 102, status: 'failed' } })
  publish()
  assert.deepEqual(notice(), { kind: 'failed', ref: 'stream/alpha', entryId: 'Alpha direct error', text: 'Alpha direct error' })
})

test('a settings-only active snapshot does not authorize a direct Island error', async (t) => {
  const alpha = { id: 'alpha', completionReplyId: null }
  const stream = storeWithStream(t, async (method) => method === 'setProjectSettings'
    ? { bot: { ...alpha, rev: 101, status: 'working' } } : hostHello)
  const { store, connect, send } = stream
  const { island, notice, publish } = await islandWithStores(t, store)
  await connect(100, 1)
  send({ type: 'bot', bot: { ...alpha, rev: 100, status: 'idle' } })
  publish()

  store.setProjectSettings(store.bots.get('alpha')!, true)
  await nextTurn()
  assert.equal(store.bots.get('alpha')?.status, 'working')
  publish()
  sendIslandError(stream, 'alpha', 'alpha', 'No observed active turn', 102, 'start_failed')
  send({ type: 'bot', bot: { ...alpha, rev: 103, status: 'failed' } })
  publish()
  assert.equal(island.summary.bots[0]?.errorId, null)
  assert.equal(notice(), null)
})

for (const counted of [true, false]) {
  test(`a same-Host Island reconnect preserves a live terminal error without replay (${counted ? 'counted' : 'legacy'})`, async (t) => {
    t.mock.timers.enable({ apis: ['setTimeout'] })
    const stream = storeWithStream(t)
    const { store, connect, send, drop, nextStream, requests } = stream
    const { island, notice, publish } = await islandWithStores(t, store)
    const rows = { alpha: { id: 'alpha', position: 1 }, beta: { id: 'beta', position: 0 } }
    await connect(100, counted ? 2 : undefined)
    send({ type: 'bot', bot: { ...rows.beta, rev: 99, status: 'working', completionReplyId: counted ? null : undefined } })
    send({ type: 'bot', bot: { ...rows.alpha, rev: 100, status: 'working', completionReplyId: counted ? null : undefined } })
    publish()
    sendIslandError(stream, 'alpha', 'alpha', 'Alpha direct error', 101)
    drop(new HostError(0, 'Link lost'))
    await nextTurn()
    const opened = nextStream()
    t.mock.timers.tick(1000)
    await opened
    assert.deepEqual(requests, [0, 101], 'reconnect asks only for events after the error')
    send({ type: 'hello', hostId: 'host', rev: 102, catchUp: counted ? 1 : undefined })
    publish()
    assert.equal(notice(), null)
    send({ type: 'bot', bot: { ...rows.alpha, rev: 102, status: 'failed', completionReplyId: counted ? null : undefined } })
    if (counted) {
      completeForIsland(stream, 'beta', 'Beta reply', 103, 0)
    } else {
      send({ type: 'entry', entry: { ...restoredEntry('beta-reply', 103, 'Beta reply'), botId: 'beta', data: { final: true, text: 'Beta reply' } } })
      send({ type: 'bot', bot: { ...rows.beta, rev: 104, status: 'idle' } })
    }
    publish()

    assert.deepEqual(notice(), {
      kind: 'finished', ref: 'stream/beta', ...(counted ? { replyId: 'Beta reply' } : {}), text: 'Beta reply',
    })
    island.dismissNotice()
    assert.deepEqual(notice(), { kind: 'failed', ref: 'stream/alpha', entryId: 'Alpha direct error', text: 'Alpha direct error' })
    assert.equal(island.summary.bots.find(({ ref }) => ref === 'stream/alpha')?.errorRev, 101)
    island.dismissNotice()
    assert.equal(notice(), null)
  })
}

for (const interruption of ['hidden', 'deleted', 'idle', 'new turn', 'other replayed error', 'rewind', 'replacement'] as const) {
  test(`the Island does not attach a captured error after ${interruption}`, async (t) => {
    const stream = storeWithStream(t)
    const { store, connect, send, requests } = stream
    const { island, notice, publish } = await islandWithStores(t, store)
    const alpha = { id: 'alpha', completionReplyId: null }
    const row = (rev: number, status: Bot['status'], extra: object = {}) => send({ type: 'bot', bot: { ...alpha, rev, status, ...extra } })
    await connect(100, 1)
    row(100, 'working', { startedAt: 100 })
    publish()
    sendIslandError(stream, 'alpha', 'alpha', 'Old direct error', 101)

    if (interruption === 'rewind' || interruption === 'replacement') {
      if (interruption === 'rewind') {
        await connect(100, 0)
        await nextTurn()
        assert.deepEqual(requests, [0, 101, 0])
        send({ type: 'hello', hostId: 'host', rev: 100, catchUp: 1 })
      } else {
        await connect(100, 1, 'new-host')
      }
      row(100, 'working', { startedAt: 100 })
      publish()
    } else if (interruption === 'other replayed error') {
      await connect(103, 2)
      assert.deepEqual(requests, [0, 101])
      sendIslandError(stream, 'alpha', 'alpha', 'A different replayed error', 102)
    } else if (interruption === 'idle') {
      row(102, 'idle')
    } else {
      const extra = interruption === 'new turn' ? { startedAt: 102 } : { [interruption]: true }
      row(102, 'working', extra)
    }
    row(103, 'failed')
    publish()
    assert.equal(island.summary.bots[0]?.errorId, null)
    assert.deepEqual(notice(), { kind: 'failed', ref: 'stream/alpha', text: null })
    island.dismissNotice()
    row(104, 'failed')
    sendIslandError(stream, 'alpha', 'alpha', 'Old direct error', 105)
    publish()
    assert.equal(notice(), null, 'neither a restamped failure nor a repeated notice reopens a card')
  })
}

test('a later /side error in the same transcript turn cannot replace or reorder the Island direct failure', async (t) => {
  const stream = storeWithStream(t)
  const { store, connect, send } = stream
  const { island, notice, publish } = await islandWithStores(t, store)
  await connect(100, 2)
  send({ type: 'bot', bot: { id: 'alpha', rev: 99, status: 'working', startedAt: 90, workingChat: 'alpha', completionReplyId: null, position: 0 } })
  send({ type: 'bot', bot: { id: 'beta', rev: 100, status: 'working', startedAt: 92, workingChat: 'beta', completionReplyId: null, position: 1 } })
  publish()

  const directText = 'The agent failed: agent process exited'
  const sendNotice = (id: string, rev: number, data: Entry['data']) => {
    const entry: Entry = { id, rev, seq: rev, botId: 'alpha', kind: 'notice', turn: 9, createdAt: rev, updatedAt: rev, data }
    send({ type: 'entry', rev, entry })
    return entry
  }
  const direct = sendNotice('direct', 101, { text: directText, style: 'error', author: 'alpha', stopReason: 'error' })
  send({ type: 'bot', bot: { id: 'alpha', rev: 102, status: 'failed', startedAt: null, workingChat: null, completionReplyId: null, position: 0 } })
  completeForIsland(stream, 'beta', 'Beta reply', 103, 1)
  const side = sendNotice('side', 105, { text: 'The side question failed: agent process exited', style: 'error', side: true })

  assert.deepEqual(store.allEntries('alpha'), [direct, side], 'the Host notices both belong to the same stored turn')
  publish()
  assert.deepEqual(notice(), { kind: 'finished', ref: 'stream/beta', replyId: 'Beta reply', text: 'Beta reply' })
  island.dismissNotice()
  assert.deepEqual(notice(), { kind: 'failed', ref: 'stream/alpha', entryId: 'direct', text: directText })
  island.dismissNotice()
  assert.equal(notice(), null)
})

test('an Island direct failure with no fresh terminal entry shows status only', async (t) => {
  const { store, connect, send } = storeWithStream(t)
  const { island, notice, publish } = await islandWithStores(t, store)
  const row = (id: string, rev: number, data: Entry['data']): Entry => ({
    id, rev, seq: rev, botId: 'alpha', kind: 'notice', turn: 9, createdAt: rev, updatedAt: rev, data,
  })
  const terminal = { text: 'The agent failed: process exited', style: 'error', author: 'alpha', stopReason: 'error' }
  const old = row('old', 99, terminal)
  await connect(100, 2)
  send({ type: 'entry', rev: old.rev, entry: old })
  send({ type: 'bot', bot: { id: 'alpha', rev: 100, status: 'working', workingChat: 'alpha', startedAt: 100, completionReplyId: null } })
  publish()

  const rows = [
    { ...old, rev: 101, updatedAt: 101 },
    row('server', 102, { text: 'The MCP server did not start.', style: 'error' }),
    row('side', 103, { text: 'The side question got no answer.', style: 'error', side: true }),
    row('embedded', 104, { ...terminal, call: 'voice-call' }),
    row('another-author', 105, { ...terminal, author: 'other' }),
    row('removed', 106, { ...terminal, removed: true }),
  ]
  for (const entry of rows) send({ type: 'entry', rev: entry.rev, entry })
  const thread = { ...row('thread-error', 107, terminal), botId: 'thread' }
  send({ type: 'threadEntry', thread: 'thread', rev: thread.rev, entry: thread })
  send({ type: 'bot', bot: { id: 'alpha', rev: 108, status: 'failed', workingChat: null, startedAt: null, completionReplyId: null } })
  publish()
  assert.deepEqual(notice(), { kind: 'failed', ref: 'stream/alpha', text: null })
  island.dismissNotice()
  assert.equal(notice(), null)
})

test('a later direct turn does not inherit an earlier captured error when their summaries coalesce', async (t) => {
  const stream = storeWithStream(t)
  const { store, connect, send } = stream
  const { island, notice, publish } = await islandWithStores(t, store)
  await connect(100, 1)
  const working = { id: 'alpha', status: 'working', workingChat: 'alpha', completionReplyId: null }
  const failed = { ...working, status: 'failed', workingChat: null, startedAt: null }
  send({ type: 'bot', bot: { ...working, rev: 100, startedAt: 100 } })
  publish()
  sendIslandError(stream, 'alpha', 'alpha', 'Earlier direct failure', 101)
  send({ type: 'bot', bot: { ...failed, rev: 102 } })
  send({ type: 'bot', bot: { ...working, rev: 103, startedAt: 103 } })
  send({ type: 'bot', bot: { ...failed, rev: 104 } })
  publish()
  assert.deepEqual(notice(), { kind: 'failed', ref: 'stream/alpha', text: null })
  island.dismissNotice()
  assert.deepEqual(notice(), { kind: 'failed', ref: 'stream/alpha', entryId: 'Earlier direct failure', text: 'Earlier direct failure' })
  island.dismissNotice()
  assert.equal(notice(), null)
})

for (const reset of ['backup restore', 'host replacement'] as const) {
  test(`a coalesced ${reset} retires active and queued Island errors only for that Host`, { timeout: 5000 }, async (t) => {
    const { FINISHED_MS } = await import('@shared/island')
    t.mock.timers.enable({ apis: ['setTimeout'] })
    const changed = storeWithStream(t, undefined, 'changed')
    const other = storeWithStream(t, undefined, 'other')
    const { island, notice, opened, publish } = await islandWithStores(t, changed.store, other.store)
    const showRoster = ({ send }: IslandTestStream, rev: number) => {
      send({ type: 'bot', bot: { id: 'member', status: 'idle', completionReplyId: null, rev: rev - 1 } })
      send({ type: 'bot', bot: { id: 'room', kind: 'group', members: ['member'], rev } })
    }
    await changed.connect(100, 2)
    showRoster(changed, 100)
    await other.connect(1000, 2)
    showRoster(other, 1000)
    publish()
    sendIslandError(other, 'member', 'room', 'Other Host error', 1001)
    publish()
    sendIslandError(changed, 'member', 'room', 'Retired queued error', 101)
    sendIslandError(changed, 'member', 'room', 'Retired active error', 102)
    publish()
    const retired = notice()!
    assert.equal(retired.text, 'Retired active error')

    if (reset === 'backup restore') {
      await changed.connect(40, 0)
      await nextTurn()
      assert.deepEqual(changed.requests, [0, 102, 0])
      changed.send({ type: 'hello', hostId: 'host', rev: 40, catchUp: 2 })
    } else {
      await changed.connect(40, 2, 'replacement')
    }
    showRoster(changed, 40)
    assert.deepEqual(changed.store.allEntries('room'), [])
    completeForIsland(other, 'member', 'New reply', 1002)
    publish()
    assert.equal(notice()?.text, 'New reply')
    t.mock.timers.tick(FINISHED_MS)
    island.openNotice(retired)
    assert.deepEqual(opened, [], 'the old card cannot open the room that reappeared after reset')
    assert.equal(notice()?.text, 'Other Host error', 'retired and valid queued errors are separated by Host')
    island.openNotice(notice()!)
    assert.deepEqual(opened, ['other/room'])
    assert.equal(notice(), null)
  })
}

test('the Island forgets old turn baselines but shows a live room failure coalesced with a Host reset', async (t) => {
  const changed = storeWithStream(t)
  const { store, connect, send } = changed
  const { island, notice, publish } = await islandWithStores(t, store)
  const room = { id: 'room', kind: 'group', members: ['member'] }
  await connect(100, 2)
  send({ type: 'bot', bot: { id: 'member', status: 'working', rev: 99 } })
  send({ type: 'bot', bot: { ...room, rev: 100 } })
  publish()
  sendIslandError(changed, 'member', 'room', 'Reused error ID', 101)
  publish()
  assert.equal(notice()?.roomRef, 'stream/room')
  island.dismissNotice()

  await connect(40, 3, 'replacement')
  send({ type: 'bot', bot: { ...room, rev: 38 } })
  sendIslandError(changed, 'member', 'member', 'Replayed direct error', 39)
  send({ type: 'bot', bot: { id: 'member', status: 'failed', rev: 40 } })
  sendIslandError(changed, 'member', 'room', 'Reused error ID', 41)
  publish()
  assert.equal(notice()?.roomRef, 'stream/room', 'store-classified live error is not deduplicated against the old Host')
  island.dismissNotice()
  assert.equal(notice(), null, 'the replayed failed turn did not finish the pre-reset working turn')
})

test('a normal Island history refetch does not retire a queued room notice outside the latest page', async (t) => {
  let schema = 1
  const stream = storeWithStream(t, async () => ({ ...hostHello, schema }))
  const { store, connect, send, requests } = stream
  const { island, notice, publish } = await islandWithStores(t, store)
  const room = { id: 'room', kind: 'group', members: ['member'] }
  await connect(100, 2)
  send({ type: 'bot', bot: { id: 'member', status: 'idle', completionReplyId: null, rev: 99 } })
  send({ type: 'bot', bot: { ...room, rev: 100 } })
  publish()
  sendIslandError(stream, 'member', 'room', 'Older room error', 101)
  publish()
  const error = notice()
  assert.equal(error?.roomRef, 'stream/room')
  completeForIsland(stream, 'member', 'New reply', 102)
  publish()
  assert.equal(notice()?.text, 'New reply')

  schema++
  await connect(104, 2)
  send({ type: 'bot', bot: { id: 'member', status: 'idle', completionReplyId: 'New reply', rev: 103 } })
  send({ type: 'bot', bot: { ...room, rev: 104 } })
  assert.deepEqual(requests, [0, 0])
  assert.deepEqual(store.allEntries('room'), [], 'catch-up can omit an older error while retaining its room')
  publish()
  assert.equal(notice()?.text, 'New reply')
  island.dismissNotice()
  assert.equal(notice(), error)
  island.dismissNotice()
  assert.equal(notice(), null)
})

test('Island notice revisions from separate Hosts are not compared', async (t) => {
  const high = storeWithStream(t, undefined, 'high')
  const low = storeWithStream(t, undefined, 'low')
  const { island, notice, publish } = await islandWithStores(t, high.store, low.store)
  await high.connect(1000, 1, 'high-host')
  await low.connect(10, 1, 'low-host')
  for (const [stream, rev] of [[high, 1000], [low, 10]] as const) {
    stream.send({ type: 'bot', bot: { id: 'member', status: 'idle', completionReplyId: null, rev } })
  }
  publish()
  completeForIsland(high, 'member', 'Higher revision, high Host', 1001)
  completeForIsland(low, 'member', 'Lower revision, low Host', 11)
  publish()
  assert.equal(notice()?.ref, 'low/member')
  island.dismissNotice()
  assert.equal(notice()?.ref, 'high/member')
  island.dismissNotice()
  assert.equal(notice(), null)
})

test('the Island advances to the room after a direct reply fades and ignores a removed target', async (t) => {
  const opened: string[] = []
  const oldWindow = globalThis.window
  Object.assign(globalThis, { window: { addEventListener: () => {}, codync: {
    speech: { available: false }, island: { setShape: () => {}, openBot: (ref: string) => opened.push(ref) },
  } } })
  t.after(() => { globalThis.window = oldWindow })
  const { IslandModel } = await import('../views/island/island-model.ts')
  const { FINISHED_MS } = await import('@shared/island')
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const island = new IslandModel()
  const member = { ref: 'c/member', name: 'Member', shape: 'blob', color: 'blue', status: 'idle', chat: 'idle',
    backend: 'Custom', detail: '', folder: '', steps: [], error: null }
  const room = 'c/room'
  const summary = (bots: IslandSummary['bots'], roomRefs: string[]) =>
    (island as unknown as { apply(summary: IslandSummary): void }).apply({ bots, roomRefs, permissions: [], usage: [] })
  summary([member], [room])
  const both = { ...member, completions: [{ id: 'reply', rev: 12, text: 'Direct' }],
    roomFailures: [{ id: 'error', rev: 11, roomRef: room, text: 'Room' }] }
  summary([both], [room])
  assert.equal(island.notice?.text, 'Direct')
  t.mock.timers.tick(FINISHED_MS)
  const notice = island.notice!
  assert.equal(notice.roomRef, room)
  summary([member], [])
  assert.equal(island.mode, 'hidden')
  island.openNotice(notice)
  assert.deepEqual(opened, [])
  summary([member], [room])
  assert.equal(island.notice, null)
})

for (const wait of ['just before expiry', 'at expiry', 'long after expiry'] as const) {
  test(`a room error does not restart a queued reply's lifetime: ${wait}`, async (t) => {
    const oldWindow = globalThis.window
    let publish!: (summary: IslandSummary) => void
    const tracked: AnalyticsEvent[] = []
    const noop = () => {}
    Object.assign(globalThis, { window: { addEventListener: noop, codync: {
      speech: { available: false },
      island: {
        onSummary: (receive: typeof publish) => { publish = receive },
        onScreen: noop, onHover: noop, onKey: noop, onVoiceKey: noop, setShape: noop,
        track: (event: AnalyticsEvent) => tracked.push(event),
        state: async () => ({ screen: { notch: null }, summary: { bots: [], permissions: [], usage: [] } }),
      },
    } } })
    t.after(() => { globalThis.window = oldWindow })
    const { IslandModel } = await import('../views/island/island-model.ts')
    const { FINISHED_MS } = await import('@shared/island')
    t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: 1000 })
    const island = new IslandModel()
    island.start()
    await nextTurn()
    const roomRef = 'c/room'
    const member = { ref: 'c/member', name: 'Member', shape: 'blob', color: 'blue', status: 'idle', chat: 'idle',
      backend: 'Custom', detail: '', folder: '', steps: [], error: null }
    const summary = (bot: IslandSummary['bots'][number]) =>
      publish({ bots: [bot], roomRefs: [roomRef], permissions: [], usage: [] })
    summary(member)
    const batch = { ...member, completions: [{ id: 'reply', rev: 11, text: 'Direct' }],
      roomFailures: [{ id: 'error', rev: 12, roomRef, text: 'Room' }] }
    summary(batch)

    if (wait === 'long after expiry') t.mock.timers.tick(20 * FINISHED_MS)
    else t.mock.timers.tick(FINISHED_MS - (wait === 'just before expiry' ? 200 : 0))
    assert.equal(island.notice?.text, 'Room', 'the error still needs explicit dismissal')
    island.dismissNotice()
    if (wait === 'just before expiry') {
      assert.equal(island.notice?.text, 'Direct')
      t.mock.timers.tick(199)
      assert.equal(island.mode, 'finished')
      t.mock.timers.tick(1)
    }
    assert.equal(island.notice, null, 'the reply is gone at its original deadline')
    summary(batch)
    assert.equal(island.mode, 'hidden', 'the same summary cannot revive a reply')
    assert.deepEqual(tracked, wait === 'just before expiry' ? [] : [{ event: 'island_queued_reply_expired' }])
  })
}

test('a live reply appears once when the next turn starts between island summaries', async (t) => {
  Object.assign(globalThis, {
    window: { addEventListener: () => {}, codync: { speech: { available: false }, island: { setShape: () => {} } } },
  })
  t.after(() => { Reflect.deleteProperty(globalThis, 'window') })
  const { IslandModel } = await import('../views/island/island-model.ts')
  const { FINISHED_MS, islandReply } = await import('@shared/island')
  const { store, receive } = storeWithAlerts()
  t.after(() => store.retire())
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'] })

  const island = new IslandModel()
  const connect = (rev: number, catchUp: number) => receive({
    type: 'hello', hostId: 'host', rev, usage: { providers: [] }, screen: null, network: null, agentSetups: null, catchUp,
  })
  const update = (rev: number, status: Bot['status'], completionReplyId: string | null, workingChat: string | null = null) => {
    const bot = normalizeBot({ id: 'a', rev, status, completionReplyId, workingChat })
    receive({ type: 'bot', bot })
  }
  const save = (id: string, rev: number, text: string) => {
    const entry: Entry = { id, botId: 'a', seq: rev, rev, turn: 1, kind: 'agent', data: { final: true, text }, createdAt: rev, updatedAt: rev }
    receive({ type: 'entry', entry })
    return entry
  }
  const sample = () => {
    const bot = store.bots.get('a')!
    const completions = store.completionIdsFor(bot)?.flatMap((id) => {
      const reply = islandReply(store.allEntries(bot.id), undefined, id)
      return reply ? [reply] : []
    })
    const summary: IslandSummary = {
      bots: [{
        ref: 'c1/a', name: 'Alpha', shape: 'blob', color: 'blue', chat: bot.status, status: bot.status,
        away: Boolean(bot.workingChat && bot.workingChat !== bot.id),
        completions,
        backend: 'Custom', folder: '', detail: '', steps: [], error: null,
      }],
      permissions: [], usage: [],
    }
    ;(island as unknown as { apply(summary: IslandSummary): void }).apply(summary)
    for (const reply of completions ?? []) store.consumeCompletion(bot.id, reply.id)
  }

  connect(10, 1)
  update(10, 'idle', null)
  sample()
  update(11, 'working', null, 'a')
  sample()
  assert.equal(island.mode, 'compact')

  update(13, 'idle', 'first-reply')
  update(14, 'working', null, 'a')
  save('unrelated', 15, 'Other visible text')
  sample()
  assert.equal(island.mode, 'compact', 'the saved reply has not arrived yet')
  const reply = save('first-reply', 12, 'The report')
  sample()
  assert.equal(island.mode, 'finished', 'the idle summary was coalesced into the next working summary')
  assert.equal(island.notice?.text, 'The report')
  t.mock.timers.tick(FINISHED_MS - 1)
  update(16, 'working', null, 'a')
  sample()
  assert.equal(island.mode, 'finished')
  t.mock.timers.tick(1)
  assert.equal(island.mode, 'compact')
  sample()
  assert.equal(island.mode, 'compact', 'another summary of the same reply stays quiet')

  update(17, 'idle', null)
  update(18, 'working', null, 'room')
  sample()
  receive({ type: 'entry', entry: { ...reply, rev: 19, updatedAt: 19, data: { ...reply.data, reactions: ['👍'] } } })
  update(20, 'idle', null)
  sample()
  assert.equal(island.mode, 'hidden', 'delegated work and reactions leave no completion')

  connect(25, 2)
  save('offline-reply', 24, 'Reply while disconnected')
  update(25, 'idle', 'offline-reply')
  sample()
  update(26, 'idle', 'offline-reply')
  sample()
  assert.equal(island.mode, 'hidden', 'catch-up and later metadata stay quiet')

  update(27, 'working', null, 'a')
  const next = save('next-reply', 28, 'The report')
  update(29, 'idle', next.id)
  sample()
  assert.equal(island.mode, 'finished', 'a distinct saved reply with identical text still appears')
  assert.equal(island.notice?.text, 'The report')
})

test('two live completions survive one Island update, including out-of-order history and a late expiry', async (t) => {
  const { FINISHED_MS } = await import('@shared/island')
  t.mock.timers.enable({ apis: ['Date'] })
  const reads = new Map<string, (result: { entries: Entry[] }) => void>()
  const { store, connect, update } = storeWithStream(t, async (method, params) => {
    if (method !== 'history') return hostHello
    return new Promise<{ entries: Entry[] }>((resolve) => reads.set((params as { entryId: string }).entryId, resolve))
  })
  await connect(1, 1)
  update('a', 1, 'working', null)
  const ids = () => store.completionIdsFor(store.bots.get('a')!)
  update('a', 2, 'idle', 'first')
  t.mock.timers.tick(100)
  update('a', 3, 'idle', 'second')
  update('a', 3, 'idle', 'second')
  assert.deepEqual(ids(), ['first', 'second'])
  assert.deepEqual([...reads.keys()], ['first', 'second'])
  for (const [id, rev] of [['second', 3], ['first', 2]] as const) {
    reads.get(id)!({ entries: [restoredEntry(id, rev, id)] })
    await nextTurn()
    assert.equal(store.completionEntry('a', id)?.data.text, id)
  }
  t.mock.timers.tick(FINISHED_MS - 100)
  assert.deepEqual(ids(), ['second'], 'only the oldest reply has expired')
  store.consumeCompletion('a', 'first')
  assert.deepEqual(ids(), ['second'])
  store.consumeCompletion('a', 'second')
  assert.deepEqual(ids(), [])
  update('a', 4, 'idle', 'second')
  assert.deepEqual(ids(), [], 'later metadata cannot replay the delivered reply')
})

test('a live completion reads its missing reply without adding it to chat history', { timeout: 5000 }, async (t) => {
  const { islandReply } = await import('@shared/island')
  const reply = { ...restoredEntry('older-reply', 2, 'The report'), data: { final: true, text: 'The report' } }
  const calls: unknown[] = []
  const { store, connect, send, update } = storeWithStream(t, async (method, params) => {
    if (method !== 'history') return hostHello
    calls.push(params)
    return { entries: [reply] }
  })
  t.after(() => storage.clear())
  await connect(203, 2)
  send({ type: 'entry', entry: { ...reply, id: 'later-step', seq: 201, rev: 202, kind: 'tool', data: {} } })
  update('a', 203, 'working', null)
  assert.deepEqual(calls, [])
  update('a', 204, 'idle', reply.id)
  await nextTurn()

  const id = lastCompletion(store, store.bots.get('a')!)
  assert.equal(id, reply.id)
  const entry = store.completionEntry('a', id!)
  assert.equal(islandReply(entry ? [entry] : [])?.text, 'The report')
  assert.deepEqual(calls, [{ botId: 'a', entryId: reply.id, limit: 1 }])
  assert.deepEqual(store.allEntries('a').map(({ id }) => id), ['later-step'])
  store.consumeCompletion('a', reply.id)
  assert.equal(update('a', 205, 'idle', reply.id), null)
  assert.equal(calls.length, 1)
})

for (const location of ['in the current window', 'below the loaded window'] as const) {
  test(`a removed reply ${location} cannot use an older completion copy`, { timeout: 5000 }, async (t) => {
    const reply = { ...restoredEntry('older-reply', 2, 'The report'), data: { final: true, text: 'The report' } }
    const later = { ...reply, id: 'later-step', seq: 201, rev: 202, kind: 'tool', data: {} }
    const { store, connect, send, update } = storeWithStream(t, async (method) =>
      method === 'history' ? { entries: [reply] } : hostHello,
    )
    t.after(() => storage.clear())
    await connect(203, 2)
    send({ type: 'entry', entry: later })
    update('a', 203, 'working', null)
    if (location === 'below the loaded window') await connect(203, 0)
    update('a', 204, 'idle', reply.id)
    await nextTurn()

    assert.equal(store.completionEntry('a', reply.id)?.data.text, 'The report')
    send({ type: 'entry', entry: { ...reply, rev: 205, data: { removed: true } } })
    assert.equal(store.entries.get('a')?.some(({ id }) => id === reply.id), location === 'in the current window')
    assert.equal(store.completionEntry('a', reply.id), undefined)
    assert.equal(lastCompletion(store, store.bots.get('a')!), null)
  })
}

test('a late completion history response cannot revive a removed reply', { timeout: 5000 }, async (t) => {
  const reply = { ...restoredEntry('older-reply', 2, 'The report'), data: { final: true, text: 'The report' } }
  let finishHistory!: (value: { entries: Entry[] }) => void
  const { store, connect, send, update } = storeWithStream(t, async (method) =>
    method === 'history' ? new Promise<{ entries: Entry[] }>((resolve) => { finishHistory = resolve }) : hostHello,
  )
  t.after(() => storage.clear())
  await connect(203, 2)
  send({ type: 'entry', entry: { ...reply, id: 'later-step', seq: 201, rev: 202, kind: 'tool', data: {} } })
  update('a', 203, 'working', null)
  await connect(203, 0)
  update('a', 204, 'idle', reply.id)
  await nextTurn()

  send({ type: 'entry', entry: { ...reply, rev: 205, data: { removed: true } } })
  finishHistory({ entries: [reply] })
  await nextTurn()
  assert.equal(store.completionEntry('a', reply.id), undefined)
  assert.equal(lastCompletion(store, store.bots.get('a')!), null)
})

for (const [placement, delivery] of [
  ['queued', 'before expiry'],
  ['queued', 'after expiry'],
  ['visible', 'before expiry'],
  ['visible', 'after expiry'],
] as const) {
  test(`Island rewind delivery ${delivery} for a ${placement} completion`, { timeout: 5000 }, async (t) => {
    const { FINISHED_MS } = await import('@shared/island')
    t.mock.timers.enable({ apis: ['Date', 'setTimeout'] })
    const queued = placement === 'queued'
    const expired = delivery === 'after expiry'
    const stream = storeWithStream(t)
    const { store, connect, send } = stream
    const { island, notice, tracked, publish, deliver } = await islandWithStores(t, store)
    await connect(100, 2)
    send({ type: 'bot', bot: { id: 'member', rev: 99, status: 'idle', completionReplyId: null } })
    send({ type: 'bot', bot: { id: 'room', rev: 100, kind: 'group', members: ['member'] } })
    publish()
    sendIslandError(stream, 'member', 'room', 'older-room-error', 101)
    completeForIsland(stream, 'member', 'removed-report', 102)
    if (queued) sendIslandError(stream, 'member', 'room', 'newer-room-error', 104)
    publish()
    assert.equal(notice()?.text, queued ? 'newer-room-error' : 'removed-report')

    t.mock.timers.tick(FINISHED_MS - 1)
    send({ type: 'entry', entry: {
      ...restoredEntry('removed-report', 105, ''), botId: 'member', data: { removed: true },
    } })
    const rewind = publish('held')
    assert.deepEqual(rewind.bots[0]?.removedCompletionIds, ['removed-report'])
    assert.deepEqual(store.retractedCompletionIdsFor('member', 'removed'), [], 'the publisher has sent the rewind')
    assert.equal(island.summary.bots[0]?.removedCompletionIds, undefined, 'the Island has not received it yet')
    if (expired) t.mock.timers.tick(2)
    assert.equal(notice()?.text, queued ? 'newer-room-error' : expired ? 'older-room-error' : 'removed-report')
    assert.deepEqual(tracked, [], 'a visible expiry does not count as a queued expiry')

    deliver(rewind)
    const expected = !expired ? [{ event: 'island_removed_completion_discarded' }]
      : queued ? [{ event: 'island_queued_reply_expired' }] : []
    assert.deepEqual(tracked, expected)
    deliver(rewind)
    if (queued) {
      assert.equal(notice()?.text, 'newer-room-error')
      island.dismissNotice()
    }
    assert.equal(notice()?.text, 'older-room-error')
    island.dismissNotice()
    assert.equal(notice(), null)
    assert.deepEqual(tracked, expected, 'repeating the summary or draining the queue does not count it again')
  })
}

test('rewinding an expired completion does not increment the removed-reply counter', { timeout: 5000 }, async (t) => {
  const { FINISHED_MS } = await import('@shared/island')
  const { analytics } = await import('./analytics.ts')
  t.mock.timers.enable({ apis: ['Date'] })
  const counter = t.mock.method(analytics, 'track', () => {})
  const { store, connect, send, update } = storeWithStream(t, async (method) =>
    method === 'history' ? { entries: [] } : hostHello,
  )
  t.after(() => storage.clear())
  await connect(203, 1)
  update('a', 203, 'working', null)
  update('a', 204, 'idle', 'expired-reply')
  await nextTurn()

  t.mock.timers.tick(FINISHED_MS)
  send({ type: 'entry', entry: { ...restoredEntry('expired-reply', 205, ''), data: { removed: true } } })
  assert.equal(lastCompletion(store, store.bots.get('a')!), null)
  assert.equal(counter.mock.callCount(), 0)
})

test('paging back to a missed reply cannot show a late completion notice', { timeout: 5000 }, async (t) => {
  const { FINISHED_MS, islandReply } = await import('@shared/island')
  t.mock.timers.enable({ apis: ['Date'] })
  const reply = { ...restoredEntry('older-reply', 2, 'The report'), data: { final: true, text: 'The report' } }
  const { store, connect, send, update } = storeWithStream(t, async (method, params) => {
    if (method !== 'history') return hostHello
    return { entries: (params as { beforeSeq?: number }).beforeSeq ? [reply] : [] }
  })
  const { publish, notice, tracked } = await islandWithStores(t, store)
  t.after(() => storage.clear())
  await connect(203, 2)
  send({ type: 'entry', entry: { ...reply, id: 'later-step', seq: 201, rev: 202, kind: 'tool', data: {} } })
  update('a', 203, 'working', null)
  publish()
  update('a', 204, 'idle', reply.id)
  assert.equal(islandReply(store.allEntries('a'), undefined, reply.id), null)

  t.mock.timers.tick(FINISHED_MS)
  await store.loadOlder('a')
  publish()
  assert.equal(islandReply(store.allEntries('a'), undefined, reply.id)?.text, 'The report')
  assert.equal(lastCompletion(store, store.bots.get('a')!), null)
  assert.equal(notice(), null)
  assert.deepEqual(tracked, [])
})

test("a model list the computer read again replaces that login's, and only that login's", () => {
  const { store, receive } = storeWithAlerts()
  const list = (id: string) => ({ models: [{ id, name: id }] })
  store.keepModels('gemini', null, list('flash'))
  store.keepModels('gemini', 'pro-7', list('neon'))
  const event = parseEvent(JSON.stringify({ type: 'models', backend: 'gemini', loginProfile: null, models: list('argon') }))
  assert.ok(event)
  receive(event)
  assert.deepEqual(store.modelsFor('gemini', null), list('argon'))
  assert.deepEqual(store.modelsFor('gemini', 'pro-7'), list('neon'))
  assert.equal(store.modelsFor('codex', null), null)
})

test("a step run on its own is read again on its event, only while its workflow is open", async () => {
  const step = { id: 's1', nodeId: 'a', status: 'done' }
  const asked: unknown[] = []
  const transport: HostTransport = {
    call: (method, body) => (method === 'workflowStep' ? (asked.push(body), Promise.resolve({ step })) : new Promise(() => {})),
    stream: () => () => {},
  }
  const { store, receive } = storeWithAlerts()
  const client = new HostClient(transport)
  Object.defineProperty(store, 'live', { get: () => client })
  const event = parseEvent(JSON.stringify({ type: 'workflow', change: 'step', workflowId: 'w1', runId: null, stepId: 's1' }))
  assert.deepEqual(event, { type: 'workflow', change: 'step', workflowId: 'w1', runId: null, stepId: 's1', enabled: undefined })
  store.setWorkflowSession({ id: 'w2', dirty: false, runId: null, followLive: true })
  receive(event)
  await new Promise((resolve) => setTimeout(resolve))
  assert.deepEqual(asked, [])
  store.setWorkflowSession({ id: 'w1', dirty: false, runId: null, followLive: true })
  receive(event)
  await new Promise((resolve) => setTimeout(resolve))
  assert.deepEqual(asked, [{ stepId: 's1' }])
  assert.deepEqual(store.workflowSoloStep, step)
})

test("a botComputers event tells that bot's open Computer tab to read its computers again", () => {
  const { store, receive } = storeWithAlerts()
  const heard: string[] = []
  store.computerWatch.watch('b1', () => heard.push('b1'))
  const event = parseEvent(JSON.stringify({ type: 'botComputers', botId: 'b1' }))
  assert.deepEqual(event, { type: 'botComputers', botId: 'b1' })
  receive(event!)
  receive({ type: 'botComputers', botId: 'b2' })
  assert.deepEqual(heard, ['b1'])
  assert.equal(parseEvent(JSON.stringify({ type: 'botComputers' })), null, 'no bot: passed over')
})

test('a models event without its agent or list is passed over', () => {
  assert.equal(parseEvent(JSON.stringify({ type: 'models', loginProfile: null, models: { models: [] } })), null)
  assert.equal(parseEvent(JSON.stringify({ type: 'models', backend: 'codex', models: {} })), null)
})

/** A store online through `transport`, the `markRead`s it sends, and the bot event of bot `b` with `work`. */
function onlineStore() {
  const sent: unknown[] = []
  const transport: HostTransport = {
    call: (method, body) => (method === 'markRead' ? (sent.push(body), Promise.resolve({})) : new Promise(() => {})),
    stream: () => () => {},
  }
  const { store, passed, receive } = storeWithAlerts()
  const client = new HostClient(transport)
  Object.defineProperty(store, 'live', { get: () => client })
  store.connection = { kind: 'online' }
  const botEvent = (work: unknown[]) => parseEvent(JSON.stringify({ type: 'bot', rev: 1, bot: { id: 'b', unread: 0, waiting: 0, dot: null, work } }))!
  return { store, passed, receive, sent, botEvent }
}

const task = (dot: string | null, status = 'done') => ({ id: 't1', status, thread: 'thread-1', origin: 'user', dot })
const settled = () => new Promise((resolve) => setTimeout(resolve))

test('a thread on screen is read on its new reply, on a white or coral row, never on amber, and its dot goes at once', async () => {
  const { store, receive, sent, botEvent } = onlineStore()
  store.setReading('view', 'thread-1', true)
  await settled()
  assert.deepEqual(sent, [{ botId: 'thread-1' }], 'shown: read')
  receive(botEvent([task('unread')]))
  await settled()
  assert.deepEqual(sent.length, 2, 'a white row is read again')
  assert.equal(store.bots.get('b')?.work[0]?.dot, null, 'and its dot goes before the host says so')
  receive(botEvent([task('needsYou', 'needsYou')]))
  await settled()
  assert.deepEqual(sent.length, 2, 'amber goes only once answered')
  assert.equal(store.bots.get('b')?.work[0]?.dot, 'needsYou')
  receive({ type: 'threadEntry', thread: 'thread-1', entry: { id: 'e1', botId: 'thread-1', kind: 'agent', data: { text: 'Done', final: true }, seq: 1, rev: 2, turn: 1, createdAt: 0, updatedAt: 0 } })
  await settled()
  assert.deepEqual(sent.length, 3, 'a new reply in it is read')
  store.setReading('view', 'thread-1', false)
  receive(botEvent([task('failed', 'failed')]))
  await settled()
  assert.deepEqual(sent.length, 3, 'off screen it stays unread')
})

test("a thread's alert passes on unless that thread is on screen", () => {
  const { store, passed, receive } = storeWithAlerts()
  store.setReading('view', 'thread-1', true)
  receive({ type: 'alert', alert: { ...alert('b'), threadId: 'thread-1' } })
  receive({ type: 'alert', alert: { ...alert('b'), threadId: 'thread-2' } })
  assert.deepEqual(passed.map((a) => a.threadId), ['thread-2'])
})

/** A store on a stream the test feeds, its `hello` answered. */
async function streaming(t: TestContext, catchUp = 0) {
  let data: (event: object, sentAt?: number) => void = () => {}
  let end = () => {}
  const transport: HostTransport = {
    call: (method) => (method === 'hello' ? Promise.resolve({ name: 'Mac', version: MIN_HOST, backends: [] }) : new Promise(() => {})),
    stream: (_path, onData, onEnd) => {
      data = (event, sentAt) => onData(JSON.stringify(event), sentAt === undefined ? undefined : { sentAt, awakeSince: 0 })
      end = () => onEnd(null)
      return () => {}
    },
  }
  const store = new BotSync({ id: 'c1', name: 'Mac', signKey: '', urls: [] }, false, () => transport, MIN_HOST)
  t.after(() => store.retire())
  store.start()
  await waitingTasks()
  data({ type: 'hello', hostId: 'h1', rev: 0, catchUp })
  await waitingTasks()
  const entry = (n: number) => ({ type: 'entry', entry: { id: `e${n}`, botId: 'b1', seq: n, rev: n, kind: 'assistant', text: `${n}`, data: {} } })
  const hello = () => data({ type: 'hello', hostId: 'h1', rev: 0, catchUp: 0 })
  return { store, send: (n: number, sentAt?: number) => data(entry(n), sentAt), end: () => end(), hello }
}

test('a hello makes every open Computer tab read its computers again: changes while away sent no event', async (t) => {
  const { store, hello } = await streaming(t)
  const heard: string[] = []
  store.computerWatch.watch('b1', () => heard.push('b1'))
  hello()
  await waitingTasks()
  assert.deepEqual(heard, ['b1'])
})

test('messages that came in while the window was busy draw it once, all of them and in order', async (t) => {
  const { store, send } = await streaming(t)
  let draws = 0
  store.subscribe(() => draws++)
  for (let n = 1; n <= 100; n++) setImmediate(() => send(n))
  await waitingTasks()
  assert.deepEqual(store.allEntries('b1').map((e) => e.seq), Array.from({ length: 100 }, (_, i) => i + 1))
  assert.equal(draws, 1)
})

test('a stream that ends hands over what it still had', async (t) => {
  const { store, send, end } = await streaming(t)
  send(1)
  end()
  assert.equal(store.allEntries('b1').length, 1)
})

test('a change that waited over 5 seconds for the window is reported once, when the next one comes in on time', async (t) => {
  const { send } = await streaming(t)
  const track = t.mock.method(analytics, 'track', (_event: AnalyticsEvent) => {})
  send(1, Date.now() - 1_000)
  send(2, Date.now() - 12_000)
  send(3, Date.now() - 13_000)
  await waitingTasks()
  assert.equal(track.mock.callCount(), 0)
  send(4, Date.now())
  send(5, Date.now() - 20_000)
  send(6, Date.now())
  await waitingTasks()
  // Sent before the connection's catch-up was taken in: it may have waited behind it.
  assert.deepEqual(track.mock.calls.map((call) => call.arguments[0]), [{ event: 'window_fell_behind', seconds: 12, catch_up: true }])
})

test('the catch-up a connection starts with is not reported however long it waited', async (t) => {
  const { send } = await streaming(t, 2)
  const track = t.mock.method(analytics, 'track', (_event: AnalyticsEvent) => {})
  send(1, Date.now() - 30_000)
  send(2, Date.now() - 30_000)
  send(3, Date.now())
  await waitingTasks()
  assert.equal(track.mock.callCount(), 0)
})

test('a closed stream hands over nothing more, and one that ends on an event that fails still says it ended', async () => {
  let data: (line: string) => void = () => {}
  let end = () => {}
  const client = new HostClient({ call: () => new Promise(() => {}), stream: (_path, onData, onEnd) => {
    data = onData
    end = () => onEnd(null)
    return () => {}
  } })
  const line = JSON.stringify({ type: 'name', name: 'Mac' })
  const handled: string[] = []
  const close = client.events(0, 'desktop', (event) => handled.push(event.type), () => {})
  data(line)
  close()
  await waitingTasks()
  assert.deepEqual(handled, [])
  let ended = false
  client.events(0, 'desktop', () => { throw new Error('unreadable') }, () => { ended = true })
  data(line)
  assert.throws(end, /unreadable/)
  assert.equal(ended, true)
})

test("a conversation's side panel and open artifact are kept as they were left, and go with its deleted bot", () => {
  const { store, receive } = storeWithAlerts()
  const panels = store.sidePanels
  panels.set('a', { open: true, filled: true, artifact: 'report' })
  panels.set('a/thread/t', { open: true })
  panels.set('ab', { open: true })
  panels.set('ab', { open: false })
  assert.deepEqual(['a', 'a/thread/t', 'ab', 'new'].map((id) => [panels.get(id).open, panels.get(id).filled]), [[true, true], [true, false], [false, false], [false, false]])
  assert.deepEqual(['a', 'a/thread/t', 'new'].map((id) => panels.get(id).artifact), ['report', null, null])
  panels.set('ab', { open: true })
  receive({ type: 'botDeleted', id: 'a', rev: 2 })
  assert.deepEqual(['a', 'a/thread/t', 'ab'].map((id) => panels.get(id).open), [false, false, true])
  assert.equal(panels.get('a').artifact, null)
})
