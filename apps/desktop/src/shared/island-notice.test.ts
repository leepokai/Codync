import assert from 'node:assert/strict'
import test from 'node:test'
import { noticeReply, type IslandNotice } from './island.ts'

const done: IslandNotice = { kind: 'finished', ref: 'c/a', since: 100 }

test('a done card shows what the bot said in that turn', () => {
  assert.equal(noticeReply(done, { reply: { text: 'Shipped', at: 150 } }), 'Shipped')
})

test('a turn that said nothing never shows an older message as new (#588)', () => {
  assert.equal(noticeReply(done, { reply: { text: 'From yesterday', at: 99 } }), null)
  assert.equal(noticeReply(done, { reply: null }), null, 'the newest message is the user\'s')
  assert.equal(noticeReply({ ...done, since: null }, { reply: { text: 'From yesterday', at: 99 } }), null)
})
