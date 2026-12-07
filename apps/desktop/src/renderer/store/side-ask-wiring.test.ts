import assert from 'node:assert/strict'
import ts from 'typescript'
import { existsSync, readFileSync } from 'node:fs'
import { registerHooks } from 'node:module'
import { test } from 'node:test'
import type { Entry, ReplyQuote } from '@shared/models'
import type { HostTransport } from '../client/host-client'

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

const storage = new Map<string, string>()
Object.assign(globalThis, {
  localStorage: { getItem: (k: string) => storage.get(k) ?? null, setItem: (k: string, v: string) => void storage.set(k, v), removeItem: (k: string) => void storage.delete(k) },
  window: { addEventListener() {}, removeEventListener() {}, matchMedia: () => ({ matches: false, addEventListener() {}, removeEventListener() {} }) },
})

const { HostClient } = await import('../client/host-client.ts')
const { BotStore } = await import('./bot-store.ts')
const { isSideAskQuote } = await import('@shared/models')

const sideQuote: ReplyQuote = { id: 'side-ask:1', author: 'side-ask', text: 'Use plan B', sideAsk: true }
const entry = (text: string, replyTo?: ReplyQuote): Entry => ({
  id: 'e1', seq: 1, botId: 'b', rev: 1, kind: 'user', turn: 1,
  data: { text, ...(replyTo ? { replyTo } : {}), status: 'failed', clientNonce: 'n1' },
  createdAt: 1, updatedAt: 1,
})
const recordTransport = (calls: Array<{ method: string; args: Record<string, unknown> }>, replyTo?: ReplyQuote): HostTransport => ({
  call: async (method, body) => {
    calls.push({ method, args: body as Record<string, unknown> })
    return method === 'send' ? { entry: entry('', replyTo) } : {}
  },
  stream: () => () => {},
})

test('HostClient sends the side conclusion text, not only a synthetic id', async () => {
  const sent: unknown[] = []
  const transport: HostTransport = {
    call: (method, body) => { sent.push([method, body]); return Promise.resolve(method === 'send' ? { entry: entry('') } : {}) },
    stream: () => () => {},
  }
  await new HostClient(transport).send('b', '', 'n1', null, [], sideQuote)
  assert.deepEqual(sent, [['send', {
    botId: 'b', text: '', clientNonce: 'n1', attachments: null,
    replyTo: 'side-ask:1', sideAsk: true, sideConclusion: 'Use plan B',
  }]])
})

test('a normal part reply still sends replyPart, without a sideConclusion', async () => {
  const sent: unknown[] = []
  const transport: HostTransport = {
    call: (method, body) => { sent.push([method, body]); return Promise.resolve(method === 'send' ? { entry: entry('') } : {}) },
    stream: () => () => {},
  }
  await new HostClient(transport).send('b', 'why?', 'n1', null, [], { id: 'e0', author: 'user', text: 'part', part: true })
  assert.deepEqual(sent[0], ['send', {
    botId: 'b', text: 'why?', clientNonce: 'n1', attachments: null,
    replyTo: 'e0', replyPart: 'part',
  }])
})

test('HostClient.sideAsk sends structured quote when given and omits it when absent', async () => {
  const sent: unknown[] = []
  const transport: HostTransport = {
    call: (method, body) => { sent.push([method, body]); return Promise.resolve({ answer: 'ok' }) },
    stream: () => () => {},
  }
  const client = new HostClient(transport)
  await client.sideAsk('b1', 'what?', [{ who: 'User', text: 'hi' }], [], { id: 'm1', author: 'Xingchi', text: 'loop\nline2' })
  await client.sideAsk('b1', 'follow up?', [{ who: 'User', text: 'hi' }], [{ question: 'what?', answer: 'ok' }], null)
  assert.deepEqual(sent, [
    ['sideAsk', {
      botId: 'b1', question: 'what?', context: [{ who: 'User', text: 'hi' }], history: [],
      quote: { id: 'm1', author: 'Xingchi', text: 'loop\nline2' },
    }],
    ['sideAsk', {
      botId: 'b1', question: 'follow up?', context: [{ who: 'User', text: 'hi' }], history: [{ question: 'what?', answer: 'ok' }],
    }],
  ])
})

test('BotStore sends and retries an empty message that carries a reply quote', async () => {
  const store = new BotStore({ id: 'c', name: 'c', signKey: '', urls: [] }, true, () => ({}) as never, '2.57.2')
  const calls: Array<{ method: string; args: Record<string, unknown> }> = []
  const client = new HostClient(recordTransport(calls, sideQuote))
  Object.assign(store, { connection: { kind: 'online' }, client })
  ;(store as unknown as { paused: boolean }).paused = false
  ;(store as unknown as { heldDrop: unknown }).heldDrop = null
  ;(store as unknown as { ready: () => Promise<unknown> }).ready = async () => client
  assert.equal(await store.send('', 'b', { nonce: 'n1', replyTo: sideQuote }), true)
  assert.equal(calls.length, 1)
  assert.equal(calls[0]!.args.replyTo, sideQuote.id)
  assert.equal(calls[0]!.args.sideConclusion, sideQuote.text)
  assert.equal(calls[0]!.args.sideAsk, true)
  assert.equal(await store.send('', 'b', { nonce: 'n2' }), false)
  assert.equal(await store.send('', 'b', { nonce: 'n3', replyTo: { id: 'e1', author: 'user', text: 'hi' } }), false)
  assert.equal(calls.length, 1, 'ordinary reply-only empty send is refused')

  const failed = store.entries.get('b')?.find((e) => e.data.clientNonce === 'n1')
  assert.ok(failed)
  store.retry(failed)
  await new Promise((resolve) => setTimeout(resolve, 0))
  assert.equal(calls.length, 2, 'retry keeps a reply-only message')
  assert.equal(calls[1]!.args.replyTo, sideQuote.id)
  assert.equal(calls[1]!.args.sideConclusion, sideQuote.text)
  store.retire()
})

test('side ask quotes are recognised by flag, author and id', () => {
  assert.equal(isSideAskQuote(sideQuote), true)
  assert.equal(isSideAskQuote({ id: 'x', author: 'side-ask', text: 'x' }), true)
  assert.equal(isSideAskQuote({ id: 'side-ask:legacy', author: 'Side question', text: 'x' }), true)
  assert.equal(isSideAskQuote({ id: 'e1', author: 'user', text: 'x' }), false)
})
