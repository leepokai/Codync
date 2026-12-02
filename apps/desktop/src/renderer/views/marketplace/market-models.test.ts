import assert from 'node:assert/strict'
import { test } from 'node:test'
import { appendPage, installedSkillId, emptyPage, replacePage } from './market-models.ts'

test('catalog pages keep every fetched row and drop duplicates', () => {
  const first = replacePage([0, 1, 2], (n) => String(n))
  const next = appendPage(first, [2, 3, 3], (n) => String(n))
  assert.deepEqual(next.items, [0, 1, 2, 3])
  assert.deepEqual(replacePage([], (n: number) => String(n)).items, emptyPage().items)
})

test('a catalog skill is matched by the id the host installs it under', () => {
  assert.equal(installedSkillId({ source: 'doc_coauthoring', installedId: 'doc-coauthoring' }), 'doc-coauthoring')
  // A host before 2.56.2 sends no id: the lowercased folder.
  assert.equal(installedSkillId({ source: 'PDF' }), 'pdf')
})
