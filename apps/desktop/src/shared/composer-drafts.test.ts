import assert from 'node:assert/strict'
import { test } from 'node:test'
import { ComposerDrafts } from './composer-drafts.ts'

function storage() {
  const data = new Map<string, string>()
  return {
    getItem: (key: string) => data.get(key) ?? null,
    setItem: (key: string, value: string) => { data.set(key, value) },
    removeItem: (key: string) => { data.delete(key) },
  }
}

function textShelf(rows: Array<[string, string]> = []) {
  const data = new Map(rows)
  return {
    data,
    load: async () => [...data],
    put: async (draft: string, text: string) => { data.set(draft, text) },
    delete: async (draft: string) => { data.delete(draft) },
  }
}

const flush = () => new Promise((resolve) => setTimeout(resolve, 0))

test('drafts survive reopening with whitespace and isolate bots and accounts', () => {
  const disk = storage()
  const drafts = new ComposerDrafts(disk, 'account/computer')
  const text = '  中文\nunfinished 🐱\n'
  drafts.set('bot', text)
  drafts.set('other', 'other draft')
  const reopened = new ComposerDrafts(disk, 'account/computer')
  assert.equal(reopened.get('bot'), text)
  assert.equal(reopened.get('other'), 'other draft')
  assert.equal(new ComposerDrafts(disk, 'other-account/computer').get('bot'), '')
  assert.equal(new ComposerDrafts(disk, 'account/other-computer').get('bot'), '')
  reopened.set('bot', '')
  assert.equal(new ComposerDrafts(disk, 'account/computer').get('bot'), '')
  assert.equal(reopened.get('other'), 'other draft')
})

test('drafts saved before quote replies stay with their chat', () => {
  const disk = storage()
  disk.setItem('drafts', JSON.stringify([['["bot",null]', 'unsent'], ['["bot","root"]', 'aside'], ['other', 'new']]))
  const drafts = new ComposerDrafts(disk, 'drafts')
  assert.equal(drafts.get('bot'), 'unsent')
  assert.equal(drafts.get('other'), 'new')
  drafts.set('other', 'newer')
  assert.equal(disk.getItem('drafts'), JSON.stringify([['bot', 'unsent'], ['other', 'newer']]))
})

test('deleting a bot removes its draft, but preserves other bots', () => {
  const drafts = new ComposerDrafts(storage(), 'drafts')
  drafts.set('bot', 'main')
  drafts.set('bot/artifact/a', 'about the artifact')
  drafts.set('other', 'keep')
  drafts.removeBot('bot')
  assert.equal(drafts.get('bot'), '')
  assert.equal(drafts.get('bot/artifact/a'), '')
  assert.equal(drafts.get('other'), 'keep')
})

test("what was pasted goes with the draft's next message, once, or with its deleted bot", () => {
  const drafts = new ComposerDrafts(storage(), 'drafts')
  drafts.addPasted('bot', ['from a page'])
  drafts.addPasted('bot', ['from a mail'])
  drafts.addPasted('bot/artifact/a', ['about the artifact'])
  drafts.addPasted('other', ['keep'])
  assert.deepEqual(drafts.takePasted('bot'), ['from a page', 'from a mail'])
  assert.deepEqual(drafts.takePasted('bot'), [])
  drafts.removeBot('bot')
  assert.deepEqual(drafts.takePasted('bot/artifact/a'), [])
  assert.deepEqual(drafts.takePasted('other'), ['keep'])
})

test('malformed or unavailable persistence does not destroy editable in-memory text', () => {
  const disk = { getItem: () => '{bad', setItem: () => { throw new Error('full') }, removeItem: () => {} }
  const drafts = new ComposerDrafts(disk, 'drafts')
  let updates = 0
  const unsubscribe = drafts.subscribe(() => updates++)
  drafts.set('bot', 'kept')
  assert.equal(drafts.get('bot'), 'kept')
  assert.equal(updates, 1)
  unsubscribe()
  drafts.set('bot', 'next')
  assert.equal(updates, 1)
})

test('late edits from a retired store cannot overwrite a reopened conversation', () => {
  const disk = storage()
  const previous = new ComposerDrafts(disk, 'account/computer')
  previous.set('bot', 'old text')
  previous.retire()
  const current = new ComposerDrafts(disk, 'account/computer')
  current.set('bot', 'new text')
  previous.set('bot', 'late edit')
  previous.clear()
  assert.equal(new ComposerDrafts(disk, 'account/computer').get('bot'), 'new text')
})

test('a full legacy storage bucket does not block drafts kept on their shelf', async () => {
  const disk = {
    getItem: () => null,
    setItem: () => { throw new Error('full') },
    removeItem: () => {},
  }
  const shelf = textShelf()
  let errors = 0
  const drafts = new ComposerDrafts(disk, 'drafts', () => errors++, shelf)
  drafts.set('bot', 'kept')
  await flush()
  assert.equal(errors, 0)
  assert.equal(shelf.data.get('bot'), 'kept')
  assert.equal(drafts.get('bot'), 'kept')
})

test('legacy drafts move to the shelf without overwriting newer saved text', async () => {
  const disk = storage()
  disk.setItem('drafts', JSON.stringify([['bot', 'legacy'], ['other', 'other legacy']]))
  const shelf = textShelf([['bot', 'already on the shelf']])
  const drafts = new ComposerDrafts(disk, 'drafts', undefined, shelf)
  await drafts.ready
  assert.equal(shelf.data.get('bot'), 'already on the shelf')
  assert.equal(shelf.data.get('other'), 'other legacy')
  assert.equal(disk.getItem('drafts'), null)
  assert.equal(drafts.get('bot'), 'already on the shelf')
  assert.equal(drafts.get('other'), 'other legacy')
})

test('text typed before saved drafts arrive is neither replaced nor overwritten', async () => {
  const shelf = textShelf([['bot', 'saved']])
  const drafts = new ComposerDrafts(storage(), 'drafts', undefined, shelf)
  drafts.set('bot', 'typed first')
  await drafts.ready
  await flush()
  assert.equal(drafts.get('bot'), 'typed first')
  assert.equal(shelf.data.get('bot'), 'typed first')
})

test('a bot removed before saved drafts arrive stays removed from the shelf', async () => {
  const shelf = textShelf([['bot', 'main'], ['bot/artifact/a', 'artifact'], ['other', 'keep']])
  const drafts = new ComposerDrafts(storage(), 'drafts', undefined, shelf)
  drafts.removeBot('bot')
  await drafts.ready
  await flush()
  assert.equal(drafts.get('bot'), '')
  assert.deepEqual([...shelf.data.keys()], ['other'])
})

test('writes queued before retirement do not overwrite a reopened draft', async () => {
  const disk = storage()
  const data = new Map<string, string>()
  let loads = 0
  let releaseFirst = () => {}
  const firstLoad = new Promise<void>((resolve) => { releaseFirst = resolve })
  const shelf = {
    data,
    load: async () => {
      if (++loads === 1) await firstLoad
      return [...data]
    },
    put: async (draft: string, text: string) => { data.set(draft, text) },
    delete: async (draft: string) => { data.delete(draft) },
  }
  const previous = new ComposerDrafts(disk, 'drafts', undefined, shelf)
  previous.set('bot', 'old text')
  previous.retire()
  const current = new ComposerDrafts(disk, 'drafts', undefined, shelf)
  current.set('bot', 'new text')
  await flush()
  releaseFirst()
  await flush()
  assert.equal(data.get('bot'), 'new text')
})

test('a draft cleared before its legacy record can move does not come back', async () => {
  const disk = storage()
  disk.setItem('drafts', JSON.stringify([['bot', 'legacy']]))
  const data = new Map<string, string>()
  let broken = true
  const shelf = {
    data,
    load: async () => {
      if (broken) throw new Error('cannot read')
      return [...data]
    },
    put: async (draft: string, text: string) => { data.set(draft, text) },
    delete: async (draft: string) => { data.delete(draft) },
  }
  const first = new ComposerDrafts(disk, 'drafts', undefined, shelf)
  await first.ready
  first.set('bot', '')
  await flush()
  assert.equal(data.get('bot'), '')
  broken = false
  const reopened = new ComposerDrafts(disk, 'drafts', undefined, shelf)
  await reopened.ready
  assert.equal(reopened.get('bot'), '')
  assert.equal(disk.getItem('drafts'), null)
})

test('a shelf read failure is not counted as a save failure', async () => {
  let saves = 0
  let restores = 0
  const shelf = {
    load: async (): Promise<Array<[string, unknown]>> => { throw new Error('cannot read') },
    put: async () => {},
    delete: async () => {},
  }
  const drafts = new ComposerDrafts(storage(), 'drafts', () => saves++, shelf, () => restores++)
  await drafts.ready
  assert.equal(saves, 0)
  assert.equal(restores, 1)
})

test('a draft typed before retirement is still kept', async () => {
  const data = new Map<string, string>()
  let loads = 0
  let releaseFirst = () => {}
  const firstLoad = new Promise<void>((resolve) => { releaseFirst = resolve })
  const shelf = {
    data,
    load: async () => {
      if (++loads === 1) await firstLoad
      return [...data]
    },
    put: async (draft: string, text: string) => { data.set(draft, text) },
    delete: async (draft: string) => { data.delete(draft) },
  }
  const drafts = new ComposerDrafts(storage(), 'drafts', undefined, shelf)
  drafts.set('bot', 'typed before closing')
  drafts.retire()
  releaseFirst()
  await flush()
  assert.equal(data.get('bot'), 'typed before closing')
})
