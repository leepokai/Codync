import assert from 'node:assert/strict'
import { test } from 'node:test'
import { pastedFiles, pastedTextKept, pasteAction, readPicked } from './composer-files.ts'

const png = new File([new Uint8Array([1, 2, 3])], 'shot.png', { type: 'image/png' })
const folder = { name: 'folder', arrayBuffer: () => Promise.reject(new Error('NotFoundError')) } as unknown as File

test('a paste the computer reads keeps its own names and contents', async () => {
  const own = [{ name: 'report.pdf', data: new Uint8Array([9]) }]
  assert.deepEqual(await pastedFiles(async () => own, [png]), own)
})

test('a paste the computer finds nothing in, or fails to read, attaches the files the event held', async () => {
  for (const fromComputer of [async () => [], () => Promise.reject(new Error('clipboard'))]) {
    const files = await pastedFiles(fromComputer, [png])
    assert.deepEqual(files.map((f) => [f.name, [...f.data]]), [['shot.png', [1, 2, 3]]])
  }
})

test('an unreadable item (a folder) is left out and an unnamed image gets a name', async () => {
  const unnamed = new File([new Uint8Array([4])], '', { type: 'image/png' })
  const files = await readPicked([folder, unnamed])
  assert.equal(files.length, 1)
  assert.match(files[0].name, /^pasted-\d+\.png$/)
})

test('plain text is the field\'s paste, files alone attach, and files with text do both', () => {
  assert.equal(pasteAction(['text/plain'], 0, 'words'), 'text')
  assert.equal(pasteAction(['Files'], 1, ''), 'files')
  assert.equal(pasteAction(['Files'], 0, ''), 'files', 'the computer reads a copied file itself')
  assert.equal(pasteAction(['text/plain', 'Files'], 1, 'caption'), 'both')
  assert.equal(pasteAction(['text/plain', 'Files'], 1, ''), 'files', 'an empty text adds nothing to the field')
})

test('a file copied in Finder or Explorer, its name as text and no files in the event, stays the field\'s paste', () => {
  assert.equal(pasteAction(['text/plain', 'Files'], 0, 'report.pdf'), 'text')
})

test('a mixed paste kept its text when the field holds it where it was pasted, Windows line ends included', () => {
  assert.equal(pastedTextKept('see: caption here', 5, 'caption'), true)
  assert.equal(pastedTextKept('see: ', 5, 'caption'), false)
  assert.equal(pastedTextKept('a\nb', 0, 'a\r\nb'), true)
})
