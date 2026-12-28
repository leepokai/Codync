import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { current } from './ui-story.mjs'

test('the phones are given the demo\'s story as it is now', async () => {
  assert.ok(await current(), 'the demo\'s story changed: run `node tools/ui-story.mjs` in apps/desktop and commit docs/reference/fixtures/ui-story.json')
})

test('the phones can verify the sample artifact before displaying it', () => {
  const file = new URL('../../../docs/reference/fixtures/ui-story.json', import.meta.url)
  const { computers } = JSON.parse(readFileSync(file, 'utf8'))
  const reports = computers.flatMap(({ answers }) => answers.filter(({ method }) => method === 'readArtifact'))
  assert.ok(reports.length)
  for (const { result: { data, size, artifact } } of reports) {
    const bytes = Buffer.from(data, 'base64')
    assert.equal(bytes.length, size)
    assert.equal(size, artifact.size)
    assert.equal(createHash('sha256').update(bytes).digest('hex'), artifact.sha256)
  }
})

test('no two entries of the story share an id, by which the phones keep them', () => {
  const file = new URL('../../../docs/reference/fixtures/ui-story.json', import.meta.url)
  const chats = new Map()
  const walk = (value) => {
    if (!value || typeof value !== 'object') return
    const { id, botId, kind, seq } = value
    if (id && botId && kind && seq !== undefined) chats.set(id, (chats.get(id) ?? new Set()).add(botId))
    Object.values(value).forEach(walk)
  }
  walk(JSON.parse(readFileSync(file, 'utf8')))
  assert.ok(chats.size)
  assert.deepEqual([...chats].filter(([, bots]) => bots.size > 1).map(([id]) => id), [])
})
