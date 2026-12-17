import assert from 'node:assert/strict'
import ts from 'typescript'
import { existsSync, readFileSync } from 'node:fs'
import { registerHooks } from 'node:module'
import { test } from 'node:test'
import type { Entry } from '@shared/models'
import type { HostEvent, HostTransport } from '../client/host-client.ts'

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
const { HostClient } = await import('../client/host-client.ts')

/** A store whose host is never reached (an edit shows before the computer answers). */
function storeOffline() {
  const transport: HostTransport = { call: () => new Promise(() => {}), stream: () => () => {} }
  return new BotStore({ id: 'c1', name: 'Mac', signKey: '', urls: [] }, true, () => transport, '2.55.0')
}

/** A store whose link is up on `transport`, so the computer's own answer comes back. */
function storeWith(transport: HostTransport) {
  const store = new BotStore({ id: 'c1', name: 'Mac', signKey: '', urls: [] }, true, () => transport, '2.55.0')
  Object.defineProperty(store, 'live', { get: () => new HostClient(transport) })
  return store
}

const heldEntry = (id = 'held-1', seq = 1): Entry => ({
  id, seq, botId: 'b', rev: 1, kind: 'user', turn: 1,
  data: { text: 'later', status: 'scheduled', notBefore: 9_999_999_999_999 }, createdAt: 0, updatedAt: 0,
})

test('retrying a failed schedule sends it again at the same time', async () => {
  const calls: { method: string; body: unknown }[] = []
  const saved: Entry = {
    id: 'saved', seq: 2, botId: 'b', rev: 1, kind: 'user', turn: 1,
    data: { text: 'later', status: 'scheduled', notBefore: 9_999_999_999_999, clientNonce: 'n1', pasted: ['later'] },
    createdAt: 0, updatedAt: 0,
  }
  const transport: HostTransport = {
    call: (method, body) => {
      calls.push({ method, body })
      return Promise.resolve({ entry: saved })
    },
    stream: () => () => {},
  }
  const store = storeWith(transport)
  const failed: Entry = {
    id: 'local-n1', seq: Number.MAX_SAFE_INTEGER, botId: 'b', rev: 0, kind: 'user', turn: 0,
    data: { text: 'later', status: 'failed', notBefore: 9_999_999_999_999, clientNonce: 'n1', pasted: ['later'] },
    createdAt: 0, updatedAt: 0,
  }
  store.entries.set('b', [failed])
  store.retry(failed)
  await new Promise((resolve) => setTimeout(resolve, 50))
  assert.equal(calls[0]?.method, 'scheduleSend')
  const body = calls[0]?.body as { notBefore?: number; clientNonce?: string; pasted?: string[] }
  assert.equal(body.notBefore, 9_999_999_999_999)
  assert.equal(body.clientNonce, 'n1')
  assert.deepEqual(body.pasted, ['later'])
  assert.equal(calls.some((c) => c.method === 'send'), false)
  store.retire()
})

test('retrying a failed send still sends it now', async () => {
  const calls: { method: string }[] = []
  const transport: HostTransport = {
    call: (method) => {
      calls.push({ method })
      return Promise.resolve({ entry: heldEntry('sent-now') })
    },
    stream: () => () => {},
  }
  const store = storeWith(transport)
  const failed: Entry = {
    id: 'local-n2', seq: Number.MAX_SAFE_INTEGER, botId: 'b', rev: 0, kind: 'user', turn: 0,
    data: { text: 'now', status: 'failed', clientNonce: 'n2' },
    createdAt: 0, updatedAt: 0,
  }
  store.entries.set('b', [failed])
  store.retry(failed)
  await new Promise((resolve) => setTimeout(resolve, 50))
  assert.equal(calls[0]?.method, 'send')
  store.retire()
})

test('recalled pasted blocks can be peeked for a schedule without being spent', () => {
  const store = storeOffline()
  // A queued message recalled to the box put its pasted blocks here, waiting for the next send.
  store.recalledPasted.set('b', ['PASTE'])
  assert.deepEqual(store.peekRecalledPasted('b'), ['PASTE'], 'a peek offers them without taking them')
  assert.deepEqual(store.peekRecalledPasted('b'), ['PASTE'], 'a cancelled schedule leaves them for a later send')
  assert.deepEqual(store.peekRecalledPasted('other'), [], 'another box has none')
  assert.deepEqual(store.takeRecalledPasted('b'), ['PASTE'], 'the send or the landed schedule spends them')
  assert.deepEqual(store.peekRecalledPasted('b'), [], 'taken once')
  store.retire()
})

test('scheduleSend sends pasted blocks with the held message', async () => {
  const calls: { method: string; body: unknown }[] = []
  const transport: HostTransport = {
    call: (method, body) => {
      calls.push({ method, body })
      return Promise.resolve({ entry: heldEntry() })
    },
    stream: () => () => {},
  }
  const store = storeWith(transport)
  await store.scheduleSend('see PASTE', 'b', 9_999_999_999_999, { pasted: ['PASTE'] })
  const body = calls[0]?.body as { pasted?: string[] }
  assert.equal(calls[0]?.method, 'scheduleSend')
  assert.deepEqual(body.pasted, ['PASTE'])
  store.retire()
})

test('a retry after another window\'s newer words sends no expectedRev', async () => {
  const calls: { method: string; body: unknown }[] = []
  const notBefore = 9_999_999_999_999
  const row = (rev: number, text: string): Entry => ({
    id: 'saved', seq: 2, botId: 'b', rev, kind: 'user', turn: 1,
    data: { text, status: 'scheduled', notBefore, clientNonce: 'n1' },
    createdAt: 0, updatedAt: 0,
  })
  let held = row(1, 'original words')
  const transport: HostTransport = {
    call: (method, body) => {
      calls.push({ method, body })
      const sent = body as { text?: string; expectedRev?: number }
      // The host writes a differing draft only when expectedRev is the row's current rev.
      if (method === 'scheduleSend' && sent.text !== held.data.text && sent.expectedRev === held.rev) {
        held = row(held.rev + 1, sent.text ?? '')
      }
      return Promise.resolve({ entry: held })
    },
    stream: () => () => {},
  }
  const store = storeWith(transport)
  const receive = (event: HostEvent) => (store as unknown as { apply(e: HostEvent): void }).apply(event)
  assert.equal((await store.scheduleSend('original words', 'b', notBefore, { nonce: 'n1' })).accepted, true)
  const first = calls[0]?.body as { expectedRev?: number }
  assert.equal(first.expectedRev, undefined, 'the first schedule has no row to correct')
  held = row(2, 'newer words')
  receive({ type: 'entry', entry: held })
  const retry = await store.scheduleSend('original words', 'b', notBefore, { nonce: 'n1' })
  const second = calls[1]?.body as { expectedRev?: number }
  assert.equal(second.expectedRev, undefined, 'a retry does not borrow the newer revision from the store')
  assert.equal(retry.accepted, false, 'the sheet stays open: the host did not take the older draft')
  assert.equal(retry.entry?.data.text, 'newer words')
  assert.equal(store.entries.get('b')?.find((e) => e.id === 'saved')?.data.text, 'newer words')
  assert.equal(calls.every((call) => call.method === 'scheduleSend'), true)
  store.retire()
})

test('a corrected retry carries the revision the sheet captured, not the live row', async () => {
  const calls: { method: string; body: unknown }[] = []
  const saved: Entry = {
    id: 'saved', seq: 2, botId: 'b', rev: 1, kind: 'user', turn: 1,
    data: { text: 'original', status: 'scheduled', notBefore: 1_000, clientNonce: 'n1' },
    createdAt: 0, updatedAt: 0,
  }
  const corrected: Entry = {
    ...saved, rev: 2,
    data: { ...saved.data, text: 'corrected', notBefore: 9_999_999_999_999 },
  }
  const transport: HostTransport = {
    call: (method, body) => {
      calls.push({ method, body })
      const sent = body as { expectedRev?: number }
      // A correction lands only when it carries the revision it was based on. Otherwise the row stays.
      return Promise.resolve({ entry: sent.expectedRev === saved.rev ? corrected : saved })
    },
    stream: () => () => {},
  }
  const store = storeWith(transport)
  store.entries.set('b', [saved])
  const receive = (event: HostEvent) => (store as unknown as { apply(e: HostEvent): void }).apply(event)
  const unread = await store.scheduleSend('corrected', 'b', 9_999_999_999_999, { nonce: 'n1' })
  const first = calls[0]?.body as { expectedRev?: number; clientNonce?: string }
  assert.equal(first.expectedRev, undefined, 'without a captured revision the retry stays read-only')
  assert.equal(first.clientNonce, 'n1')
  receive({
    type: 'entry',
    entry: { ...saved, rev: 2, data: { ...saved.data, text: 'newer words' } },
  })
  await store.scheduleSend('corrected', 'b', 9_999_999_999_999, { nonce: 'n1', baseRev: 1 })
  const second = calls[1]?.body as { expectedRev?: number }
  assert.deepEqual(calls.map((call) => call.method), ['scheduleSend', 'scheduleSend'])
  assert.equal(second.expectedRev, 1, 'the next submit sends the revision the sheet captured, not the live row')
  assert.equal(unread.accepted, false)
  store.retire()
})

test('a corrected retry shows the row the host saved, and never corrects it itself', async () => {
  const calls: { method: string; body: unknown }[] = []
  // The host answers the nonce with the corrected row (the retry is owned by the host, not the desktop).
  const corrected: Entry = {
    id: 'saved', seq: 2, botId: 'b', rev: 2, kind: 'user', turn: 1,
    data: { text: 'corrected', status: 'scheduled', notBefore: 9_999_999_999_999, clientNonce: 'n1' },
    createdAt: 0, updatedAt: 0,
  }
  const transport: HostTransport = {
    call: (method, body) => {
      calls.push({ method, body })
      if (method === 'scheduleSend') return Promise.resolve({ entry: corrected })
      return Promise.reject(new Error(method))
    },
    stream: () => () => {},
  }
  const store = storeWith(transport)
  assert.equal((await store.scheduleSend('corrected', 'b', 9_999_999_999_999, { nonce: 'n1' })).accepted, true)
  assert.deepEqual(calls.map((call) => call.method), ['scheduleSend'], 'the desktop makes no second call: host logic lives in the host')
  assert.equal(store.entries.get('b')?.[0]?.data.text, 'corrected', 'the returned row is shown as the host says it')
  store.retire()
})

test('a retry whose saved row already matches does not write it again', async () => {
  const calls: string[] = []
  const saved: Entry = {
    id: 'saved', seq: 2, botId: 'b', rev: 1, kind: 'user', turn: 1,
    data: { text: 'see COPIED', status: 'scheduled', notBefore: 9_999_999_999_999, pasted: ['COPIED'] },
    createdAt: 0, updatedAt: 0,
  }
  const transport: HostTransport = {
    call: (method) => {
      calls.push(method)
      return Promise.resolve({ entry: saved })
    },
    stream: () => () => {},
  }
  const store = storeWith(transport)
  assert.equal(
    (await store.scheduleSend('see COPIED', 'b', 9_999_999_999_999, { nonce: 'n1', pasted: [' COPIED '] })).accepted,
    true,
  )
  assert.deepEqual(calls, ['scheduleSend'])
  store.retire()
})

test('a corrected retry of a message that already fired stays open', async () => {
  const calls: string[] = []
  const fired: Entry = {
    id: 'saved', seq: 2, botId: 'b', rev: 3, kind: 'user', turn: 1,
    data: { text: 'original', status: 'sent', notBefore: 1_000, clientNonce: 'n1' },
    createdAt: 0, updatedAt: 0,
  }
  const transport: HostTransport = {
    call: (method) => {
      calls.push(method)
      return Promise.resolve({ entry: fired })
    },
    stream: () => () => {},
  }
  const store = storeWith(transport)
  assert.equal((await store.scheduleSend('corrected', 'b', 9_999_999_999_999, { nonce: 'n1' })).accepted, false)
  assert.deepEqual(calls, ['scheduleSend'], 'a fired row is not rewritten')
  store.retire()
})

test('an identical retry of a cancelled schedule stays open', async () => {
  const calls: string[] = []
  const cancelled: Entry = {
    id: 'saved', seq: 2, botId: 'b', rev: 4, kind: 'user', turn: 1,
    data: { text: 'same', status: 'cancelled', removed: true, notBefore: 9_999_999_999_999, clientNonce: 'n1' },
    createdAt: 0, updatedAt: 0,
  }
  const transport: HostTransport = {
    call: (method) => {
      calls.push(method)
      return Promise.resolve({ entry: cancelled })
    },
    stream: () => () => {},
  }
  const store = storeWith(transport)
  assert.equal((await store.scheduleSend('same', 'b', 9_999_999_999_999, { nonce: 'n1' })).accepted, false)
  assert.deepEqual(calls, ['scheduleSend'], 'echoing a cancelled row is not a schedule')
  store.retire()
})

test('editing and clearing a schedule send the pasted blocks from the sheet', async () => {
  const calls: { method: string; body: unknown }[] = []
  const held = heldEntry()
  const transport: HostTransport = {
    call: (method, body) => {
      calls.push({ method, body })
      return Promise.resolve({ entry: { ...held, rev: 2, data: { ...held.data, pasted: ['COPIED'] } } })
    },
    stream: () => () => {},
  }
  const store = storeWith(transport)
  store.entries.set('b', [held])
  assert.equal(await store.updateScheduled(held, { text: 'see COPIED', pasted: [' COPIED '] }), true)
  assert.equal(await store.sendScheduledNow(held, 'see COPIED', ['COPIED']), true)
  const edited = calls[0]?.body as { pasted?: string[]; text?: string }
  const cleared = calls[1]?.body as { pasted?: string[]; text?: string }
  assert.equal(calls[0]?.method, 'updateScheduled')
  assert.deepEqual(edited.pasted, ['COPIED'])
  assert.equal(calls[1]?.method, 'sendScheduledNow')
  assert.deepEqual(cleared.pasted, ['COPIED'])
  assert.equal(cleared.text, 'see COPIED')
  store.retire()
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

test("the computer's own answer for a below-window edit goes to the held copy too", async () => {
  const held = heldEntry()
  const newer: Entry = { ...held, id: 'newer', seq: 100, rev: 5, data: { text: 'newest in the loaded window', status: 'sent' } }
  const saved: Entry = { ...held, rev: 2, data: { ...held.data, text: 'saved outside the window' } }
  const transport: HostTransport = {
    call: (method) => (method === 'updateScheduled' ? Promise.resolve({ entry: saved }) : new Promise(() => {})),
    stream: () => () => {},
  }
  const store = storeWith(transport)
  store.entries.set('b', [newer])
  ;(store as unknown as { hello: unknown }).hello = { version: '2.55.0', scheduleSend: true, held: [held] }

  store.updateScheduled(held, { text: 'saved outside the window' })
  await new Promise((resolve) => setTimeout(resolve, 50))

  assert.deepEqual(store.entries.get('b'), [newer], 'the answer does not open a gap either')
  assert.equal(store.hello?.held?.[0]?.data.text, 'saved outside the window', 'the tray shows what the host saved')
  store.retire()
})

test('a refused below-window edit puts the held copy back', async () => {
  const held = heldEntry()
  const newer: Entry = { ...held, id: 'newer', seq: 100, rev: 5, data: { text: 'newest in the loaded window', status: 'sent' } }
  const transport: HostTransport = {
    call: () => Promise.reject(new Error('the scheduled time must be at least 30 seconds out')),
    stream: () => () => {},
  }
  const store = storeWith(transport)
  store.entries.set('b', [newer])
  ;(store as unknown as { hello: unknown }).hello = { version: '2.55.0', scheduleSend: true, held: [held] }

  store.updateScheduled(held, { notBefore: 1_000 })
  await new Promise((resolve) => setTimeout(resolve, 50))

  assert.equal(store.hello?.held?.[0]?.data.notBefore, held.data.notBefore, 'the tray goes back to the saved time')
  assert.deepEqual(store.entries.get('b'), [newer])
  assert.match(store.lastError ?? '', /at least 30 seconds/)
  store.retire()
})

test('an edit resolves to whether the host took it, so the sheet knows to stay open', async () => {
  const held = heldEntry()
  const saved: Entry = { ...held, rev: 2, data: { ...held.data, text: 'saved' } }
  const transport: HostTransport = {
    call: (method, body) =>
      method === 'updateScheduled' && (body as { text?: string }).text === 'saved'
        ? Promise.resolve({ entry: saved })
        : Promise.reject(new Error('that message changed underneath you; take another look')),
    stream: () => () => {},
  }
  const store = storeWith(transport)
  store.entries.set('b', [held])

  assert.equal(await store.updateScheduled(held, { text: 'saved' }), true, 'the host took the words')
  assert.equal(await store.updateScheduled(held, { text: 'refused' }), false, 'a refusal is reported, not closed over')
  store.retire()
})

test('cancelling a schedule below the loaded window takes it back without touching the transcript', async () => {
  const held = heldEntry()
  const newer: Entry = { ...held, id: 'newer', seq: 100, rev: 5, data: { text: 'newest in the loaded window', status: 'sent' } }
  // The host refuses: the message fired under the tray row.
  const transport: HostTransport = {
    call: () => Promise.reject(new Error("that message isn't scheduled any more")),
    stream: () => () => {},
  }
  const store = storeWith(transport)
  store.entries.set('b', [newer])
  ;(store as unknown as { hello: unknown }).hello = { version: '2.55.0', scheduleSend: true, held: [held] }

  store.cancelScheduled(held)
  assert.deepEqual(store.hello?.held, [], 'the tray takes it back at once')
  await new Promise((resolve) => setTimeout(resolve, 50))

  assert.deepEqual(store.entries.get('b'), [newer], 'neither the cancel nor its undo opens a gap')
  assert.deepEqual(store.hello?.held, [held], 'a failed cancel puts the held copy back')
  assert.match(store.lastError ?? '', /isn't scheduled any more/)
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

test('a schedule retry drops the optimistic row when the saved id is already in the list', async () => {
  const notBefore = 9_999_999_999_999
  const saved: Entry = {
    id: 'saved', seq: 2, botId: 'b', rev: 4, kind: 'user', turn: 0,
    data: { text: 'later', status: 'scheduled', notBefore, clientNonce: 'n1' },
    createdAt: 0, updatedAt: 0,
  }
  const transport: HostTransport = {
    call: () => Promise.resolve({ entry: saved }),
    stream: () => () => {},
  }
  const store = storeWith(transport)
  store.entries.set('b', [saved])
  await store.scheduleSend('later', 'b', notBefore, { nonce: 'n1' })
  const rows = store.entries.get('b') ?? []
  assert.equal(rows.some((entry) => entry.id === 'local-n1'), false)
  assert.equal(rows.filter((entry) => entry.id === 'saved').length, 1)
  store.retire()
})

test('the first schedule save replaces the optimistic row', async () => {
  const notBefore = 9_999_999_999_999
  const saved: Entry = {
    id: 'saved', seq: 2, botId: 'b', rev: 1, kind: 'user', turn: 0,
    data: { text: 'later', status: 'scheduled', notBefore, clientNonce: 'n2' },
    createdAt: 0, updatedAt: 0,
  }
  const transport: HostTransport = {
    call: () => Promise.resolve({ entry: saved }),
    stream: () => () => {},
  }
  const store = storeWith(transport)
  await store.scheduleSend('later', 'b', notBefore, { nonce: 'n2' })
  const rows = store.entries.get('b') ?? []
  assert.deepEqual(rows.map((entry) => entry.id), ['saved'])
  store.retire()
})

test('a retry response below the loaded window goes to the held list', async () => {
  const notBefore = 9_999_999_999_999
  const saved: Entry = {
    id: 'saved', seq: 2, botId: 'b', rev: 4, kind: 'user', turn: 0,
    data: { text: 'later', status: 'scheduled', notBefore, clientNonce: 'n1' },
    createdAt: 0, updatedAt: 0,
  }
  const newer: Entry = {
    id: 'newer', seq: 100, botId: 'b', rev: 5, kind: 'user', turn: 1,
    data: { text: 'newest in the loaded window', status: 'sent' },
    createdAt: 0, updatedAt: 0,
  }
  const transport: HostTransport = {
    call: () => Promise.resolve({ entry: saved }),
    stream: () => () => {},
  }
  const store = storeWith(transport)
  store.entries.set('b', [newer])
  ;(store as unknown as { hello: unknown }).hello = { version: '2.55.0', scheduleSend: true, held: [] }
  await store.scheduleSend('later', 'b', notBefore, { nonce: 'n1' })
  assert.deepEqual(store.entries.get('b')?.map((entry) => entry.id), ['newer'], 'the old row does not open a gap in history paging')
  assert.equal(store.hello?.held?.[0]?.id, 'saved')
  assert.equal(store.hello?.held?.[0]?.data.text, 'later')
  assert.equal((store.entries.get('b') ?? []).some((entry) => entry.id === 'local-n1'), false)
  store.retire()
})
