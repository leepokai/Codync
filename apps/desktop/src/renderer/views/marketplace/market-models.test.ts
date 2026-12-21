import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Backend } from '@shared/models'
import { appendPage, installedSkillId, emptyPage, replacePage, visibleMarketplaceAgents } from './market-models.ts'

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

test('disabled and uninstalled agents stay hidden during search until the user reveals them', () => {
  const backend = (id: string, name: string, installed: boolean, enabled = true): Backend => ({
    id, name, available: true, command: id, installHint: '', installed, enabled,
    curated: !installed,
  })
  const agents = [backend('ready', 'Ready agent', true), backend('off', 'Disabled agent', true, false), backend('catalog', 'Catalog agent', false)]
  assert.deepEqual(visibleMarketplaceAgents(agents, '', false).map((b) => b.id), ['ready'])
  assert.deepEqual(visibleMarketplaceAgents(agents, 'disabled', false), [])
  assert.deepEqual(visibleMarketplaceAgents(agents, 'disabled', true).map((b) => b.id), ['off'])
  assert.deepEqual(visibleMarketplaceAgents(agents, 'catalog', false), [])
  assert.deepEqual(visibleMarketplaceAgents(agents, 'catalog', true).map((b) => b.id), ['catalog'])
})
