import assert from 'node:assert/strict'
import ts from 'typescript'
import { existsSync, readFileSync } from 'node:fs'
import { registerHooks } from 'node:module'
import { test } from 'node:test'
import type { Entry } from '@shared/models'
import type { HostTransport } from '../client/host-client.ts'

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
  window: { addEventListener() {}, removeEventListener() {} },
})

const { BotStore } = await import('./bot-store.ts')

/** A store whose host is never reached (an edit shows before the computer answers). */
function storeOffline() {
  const transport: HostTransport = { call: () => new Promise(() => {}), stream: () => () => {} }
  return new BotStore({ id: 'c1', name: 'Mac', signKey: '', urls: [] }, true, () => transport, '2.55.0')
}

const heldEntry = (id = 'held-1', seq = 1): Entry => ({
  id, seq, botId: 'b', rev: 1, kind: 'user', turn: 1,
  data: { text: 'later', status: 'scheduled', notBefore: 9_999_999_999_999 }, createdAt: 0, updatedAt: 0,
})

test('editing a schedule below the loaded window updates its held copy, not the transcript', () => {
  const store = storeOffline()
  const held = heldEntry()
  const newer: Entry = { ...held, id: 'newer', seq: 100, rev: 5, data: { text: 'newest in the loaded window', status: 'sent' } }
  store.entries.set('b', [newer])
  ;(store as unknown as { hello: unknown }).hello = { version: '2.55.0', scheduleSend: true, held: [held] }

  store.updateScheduled(held, { text: 'edited outside the window', notBefore: 8_888_888_888_888 })

  assert.deepEqual(
    store.hello?.held?.map((e) => [e.data.text, e.data.notBefore]),
    [['edited outside the window', 8_888_888_888_888]],
    'the tray shows the edit',
  )
  assert.deepEqual(store.entries.get('b'), [newer], 'the old row does not open a gap in history paging')
  store.retire()
})

test('editing a schedule in the loaded window still shows on its row', () => {
  const store = storeOffline()
  const waiting: Entry = { ...heldEntry('waiting', 100), data: { text: 'first draft', status: 'queued' } }
  store.entries.set('b', [waiting])
  ;(store as unknown as { hello: unknown }).hello = { version: '2.55.0', scheduleSend: true, held: [] }

  store.updateScheduled(waiting, { text: 'held and edited', notBefore: 8_888_888_888_888 })

  const row = store.entries.get('b')?.find((e) => e.id === 'waiting')
  assert.equal(row?.data.text, 'held and edited')
  assert.equal(row?.data.status, 'scheduled', 'a queued message given a time shows as held at once')
  assert.deepEqual(store.hello?.held ?? [], [], 'a row in the transcript is not duplicated into the tray')
  store.retire()
})
