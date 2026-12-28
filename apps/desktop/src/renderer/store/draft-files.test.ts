import assert from 'node:assert/strict'
import { test } from 'node:test'
import { DraftFiles, type DraftFileShelf } from './draft-files.ts'
import type { OutgoingFile } from './outgoing-files.ts'

function shelf(saved: Array<[string, unknown]> = []) {
  const rows = new Map<string, unknown>(saved)
  const disk: DraftFileShelf = {
    load: async () => [...rows],
    put: async (draft, files) => { rows.set(draft, files) },
    delete: async (draft) => { rows.delete(draft) },
  }
  return { rows, disk }
}

const file = (id: string): OutgoingFile => ({ id, name: `${id}.png`, data: new Uint8Array([1, 2, 3]) })
const settle = () => new Promise((resolve) => setTimeout(resolve, 0))

test('a draft keeps its files across reopening, apart from other drafts', async () => {
  const { rows, disk } = shelf()
  const drafts = new DraftFiles(disk, () => assert.fail('nothing lost'), () => assert.fail('saves'))
  await drafts.ready
  drafts.set('bot', [file('a')])
  drafts.set('bot/artifact/x', [file('b')])
  await settle()
  const reopened = new DraftFiles(disk, () => assert.fail('nothing lost'), () => {})
  await reopened.ready
  assert.deepEqual(reopened.get('bot').map((f) => f.id), ['a'])
  assert.deepEqual(reopened.get('bot/artifact/x').map((f) => f.id), ['b'])
  reopened.set('bot', [])
  await settle()
  assert.equal(rows.has('bot'), false)
  assert.equal(rows.has('bot/artifact/x'), true)
})

test('an unreadable saved file is left out and counted', async () => {
  const { rows, disk } = shelf([['bot', [file('a'), { id: 'b', name: 'b.txt' }]], ['other', 'garbage']])
  let lost = 0
  const drafts = new DraftFiles(disk, (n) => { lost = n }, () => {})
  await drafts.ready
  await settle()
  assert.equal(lost, 2)
  assert.deepEqual(drafts.get('bot').map((f) => f.id), ['a'])
  assert.equal(rows.has('other'), false, 'the broken record is cleaned up')
})

test('a shelf that cannot be read reports it, and files added meanwhile stay', async () => {
  let lost: number | null = null
  const drafts = new DraftFiles({ load: () => Promise.reject(new Error('blocked')), put: async () => {}, delete: async () => {} },
    (n) => { lost = n }, () => {})
  drafts.set('bot', [file('a')])
  await drafts.ready
  assert.equal(lost, 0)
  assert.deepEqual(drafts.get('bot').map((f) => f.id), ['a'])
})

test('files added before the saved ones arrive go after them; a deleted bot takes its drafts files', async () => {
  const { rows, disk } = shelf([['bot', [file('saved')]], ['bot/thread/new', [file('t')]], ['other', [file('o')]]])
  const drafts = new DraftFiles(disk, () => {}, () => {})
  drafts.set('bot', [file('new')])
  await drafts.ready
  assert.deepEqual(drafts.get('bot').map((f) => f.id), ['saved', 'new'])
  drafts.removeBot('bot')
  await settle()
  assert.deepEqual([...rows.keys()], ['other'])
  assert.equal(drafts.get('bot').length, 0)
})

test('a draft emptied before the saved files arrive stays empty', async () => {
  const { rows, disk } = shelf([['bot', [file('saved')]]])
  const drafts = new DraftFiles(disk, () => {}, () => {})
  drafts.set('bot', [])
  await drafts.ready
  await settle()
  assert.equal(drafts.get('bot').length, 0)
  assert.equal(rows.has('bot'), false)
})
