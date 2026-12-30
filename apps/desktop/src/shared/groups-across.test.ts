import assert from 'node:assert/strict'
import { test } from 'node:test'
import { byComputer, isUndelivered, memberLine, normalizeCandidates, unreadable } from './groups-across.ts'
import { normalizeBot, type Entry, type EntryData } from './models.ts'

const tr = (text: string) => text

test("a group says who has it and which bots of other computers are in it; one of this computer's has neither", () => {
  const row = normalizeBot({
    id: 'g', kind: 'group', ownedBy: { computer: 'laptop', reach: 'away', group: 'g1' },
    remoteMembers: [{ id: 'lead@laptop', name: 'Lead', about: '', avatarColor: 'red', avatarShape: 'hex', computer: 'laptop', state: 'allowed' }],
  })
  assert.deepEqual(row.ownedBy, { computer: 'laptop', reach: 'away', group: 'g1' })
  assert.equal(memberLine(row.remoteMembers[0]!, tr), 'On laptop')
  const own = normalizeBot({ id: 'h', kind: 'group' })
  assert.deepEqual([own.ownedBy, own.remoteMembers], [null, []])
})

test('a state from a newer computer reads as one not there yet, never as one that takes part', () => {
  const raw = { id: 'g', ownedBy: { computer: 'laptop', reach: 'later', group: 'g1' }, remoteMembers: [{ id: 'lead@laptop', state: 'later' }] }
  const row = normalizeBot(raw as unknown as Parameters<typeof normalizeBot>[0])
  assert.equal(row.ownedBy?.reach, 'connecting')
  assert.equal(memberLine(row.remoteMembers[0]!, tr), 'Asked once laptop is back')
})

test('the bots a group can take in stand under their computers', () => {
  const bots = normalizeCandidates([{ id: 'a@desk', name: 'A', computer: 'desk', online: true }, { id: 'b@vps', computer: 'vps', cloud: true }, { id: 'c@desk', name: 'C', computer: 'desk' }, { name: 'no id' }])
  assert.deepEqual(byComputer(bots).map(({ computer, bots }) => [computer, bots.map((b) => b.name)]), [['desk', ['A', 'C']], ['vps', ['b@vps']]])
  assert.deepEqual(bots.map((b) => [b.online, b.cloud]), [[true, false], [false, true], [false, false]])
})

test('only a group that can be read has nothing to explain', () => {
  const said = (['here', 'connecting', 'away', 'refused'] as const).map((reach) => unreadable({ computer: 'laptop', reach, group: 'g' }, tr))
  assert.equal(said[0], null)
  assert.ok(said.slice(1).every((words) => words?.includes('laptop')))
})

test('a message waits until its group has it, also once it was refused, and no longer once taken back', () => {
  const entry = (data: EntryData): Entry => ({ id: 'e', seq: 1, botId: 'g', rev: 1, kind: 'user', turn: 1, data, createdAt: 0, updatedAt: 0 })
  assert.ok(isUndelivered(entry({ status: 'queued', waitsFor: 'laptop' })))
  assert.ok(isUndelivered(entry({ status: 'failed', waitsFor: 'laptop', error: 'no' })))
  assert.ok(!isUndelivered(entry({ status: 'cancelled', removed: true, waitsFor: 'laptop' })))
  assert.ok(!isUndelivered(entry({ status: 'queued' })))
})
