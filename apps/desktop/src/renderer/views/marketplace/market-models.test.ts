import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { HostClient } from '../../client/host-client'
import { appendPage, installedSkillId, emptyPage, loginModeForSetup, market, replacePage } from './market-models.ts'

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

test('agentSetup keeps remote and SSH sign-in on device auth while letting this computer decide', async () => {
  assert.equal(loginModeForSetup(true), undefined)
  assert.equal(loginModeForSetup(false), 'device')

  const calls: Array<{ method: string; body: Record<string, unknown> }> = []
  const client = {
    call: async (method: string, body: Record<string, unknown>) => {
      calls.push({ method, body })
      return { term: 't1' }
    },
  } as unknown as HostClient

  await market.agentSetup(client, 'codex', 'login', null, 80, 24, undefined, loginModeForSetup(true))
  await market.agentSetup(client, 'codex', 'login', null, 80, 24, undefined, loginModeForSetup(false))
  await market.agentSetup(client, 'codex', 'login', null, 80, 24, 'prof-1', loginModeForSetup(false))

  assert.equal(calls.length, 3)
  assert.equal('loginMode' in calls[0]!.body, false)
  assert.equal(calls[1]!.body.loginMode, 'device')
  assert.equal(calls[2]!.body.loginProfile, 'prof-1')
  assert.equal(calls[2]!.body.loginMode, 'device')
})
