import assert from 'node:assert/strict'
import { test } from 'node:test'
import { ComposerDrafts, type RecalledThreadEntry } from './composer-drafts.ts'

function storage() {
  const data = new Map<string, string>()
  return { getItem: (key: string) => data.get(key) ?? null, setItem: (key: string, value: string) => { data.set(key, value) } }
}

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

test('a file-only Edit draft retains its original queue entries across reload and text changes', () => {
  const disk = storage()
  const key = 'bot/thread/task'
  const origin: RecalledThreadEntry = {
    computerId: 'computer', hostId: 'host', botId: 'bot', taskId: 'task', threadId: 'thread', entryId: 'original', seq: 12,
  }
  const drafts = new ComposerDrafts(disk, 'drafts')
  drafts.set(key, '', origin)
  const reopened = new ComposerDrafts(disk, 'drafts')
  assert.deepEqual(reopened.threadRecalls(key), [origin])
  const other = { ...origin, entryId: 'older', seq: 10 }
  reopened.set(key, '  revised\n', other)
  const edited = new ComposerDrafts(disk, 'drafts')
  assert.equal(edited.get(key), '  revised\n')
  assert.deepEqual(edited.threadRecalls(key), [origin, other])
  edited.remove(key)
  assert.deepEqual(new ComposerDrafts(disk, 'drafts').threadRecalls(key), [])
})

test('an unreadable Edit origin keeps text but cannot look like an ordinary draft', () => {
  const disk = storage()
  disk.setItem('drafts', JSON.stringify([['bot/thread/task', 'edited', [{ entryId: 'missing scope' }]], ['bot', 'ordinary']]))
  const drafts = new ComposerDrafts(disk, 'drafts')
  assert.equal(drafts.get('bot/thread/task'), 'edited')
  assert.equal(drafts.threadRecalls('bot/thread/task'), null)
  assert.deepEqual(drafts.threadRecalls('bot'), [])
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

test('malformed or unavailable persistence does not destroy editable in-memory text', () => {
  const disk = { getItem: () => '{bad', setItem: () => { throw new Error('full') } }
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
