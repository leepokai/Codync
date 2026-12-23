import { test } from 'node:test'
import assert from 'node:assert/strict'
import { current } from './ui-story.mjs'

test('the phones are given the demo\'s story as it is now', async () => {
  assert.ok(await current(), 'the demo\'s story changed: run `node tools/ui-story.mjs` in apps/desktop and commit docs/reference/fixtures/ui-story.json')
})
