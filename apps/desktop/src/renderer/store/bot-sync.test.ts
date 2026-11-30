import assert from 'node:assert/strict'
import ts from 'typescript'
import { existsSync, readFileSync } from 'node:fs'
import { registerHooks } from 'node:module'
import { test } from 'node:test'
import type { HostAlert } from '@shared/alerts'
import type { HostEvent, HostTransport } from '../client/host-client'

registerHooks({ resolve(specifier, context, nextResolve) {
  if (specifier.startsWith('@shared/')) return nextResolve(new URL(`../../shared/${specifier.slice(8)}.ts`, import.meta.url).href, context)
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
  localStorage: { getItem: (k: string) => storage.get(k) ?? null, setItem: (k: string, v: string) => void storage.set(k, v), removeItem: (k: string) => void storage.delete(k) },
})

const { BotSync } = await import('./bot-sync.ts')
const { HostClient, parseEvent } = await import('../client/host-client.ts')

/** A store whose host is never reached, and the alerts it passes on. */
function storeWithAlerts() {
  const transport: HostTransport = { call: () => new Promise(() => {}), stream: () => () => {} }
  const store = new BotSync({ id: 'c1', name: 'Mac', signKey: '', urls: [] }, true, () => transport, '2.51.0')
  const passed: HostAlert[] = []
  store.onAlert = (alert) => passed.push(alert)
  // `apply` is the events stream's handler.
  const receive = (event: HostEvent) => (store as unknown as { apply(e: HostEvent): void }).apply(event)
  return { store, passed, receive }
}

const alert = (botId: string): HostAlert => ({ botId, kind: 'done', title: botId, body: 'Finished.' })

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
