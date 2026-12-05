import assert from 'node:assert/strict'
import { test } from 'node:test'
import { groupTaskLines, groupTaskOf, groupTaskTarget } from './group-task.ts'

const same = (text: string) => text

test("a member's task in a group reads as sent, and one this app can't read is left to the entry's text", () => {
  assert.deepEqual(groupTaskOf({ bot: 'b1', task: 't1', title: 'Ship it', status: 'done', summary: 'Merged' }), { bot: 'b1', task: 't1', title: 'Ship it', status: 'done', summary: 'Merged' })
  assert.deepEqual(groupTaskOf({ bot: 'b1', task: 't1', title: 'Ship it', status: 'started', summary: '' }), { bot: 'b1', task: 't1', title: 'Ship it', status: 'started' })
  assert.equal(groupTaskOf(undefined), null)
  assert.equal(groupTaskOf({ bot: 'b1', task: 't1', title: 'Ship it', status: 'paused' }), null, 'a newer status')
  assert.equal(groupTaskOf({ bot: 'b1', title: 'Ship it', status: 'done' }), null, 'no task')
})

test('the first line says how the task stands in the reader’s language, with the title filled in after translating', () => {
  const zh: Record<string, string> = { 'Started: {title}': '已開始：{title}', "Couldn't finish: {title}": '未能完成：{title}' }
  const tr = (text: string) => zh[text] ?? text
  // A title that looks like a placeholder stays as written.
  assert.deepEqual(groupTaskLines({ bot: 'b', task: 't', title: 'Fix {title}', status: 'started' }, tr), { head: '已開始：Fix {title}', summary: null })
  assert.deepEqual(groupTaskLines({ bot: 'b', task: 't', title: 'Audit', status: 'failed', summary: 'Tests broke' }, tr), { head: '未能完成：Audit', summary: 'Tests broke' })
  assert.equal(groupTaskLines({ bot: 'b', task: 't', title: 'Audit', status: 'done' }, same).head, 'Finished: Audit')
  assert.equal(groupTaskLines({ bot: 'b', task: 't', title: 'Audit', status: 'stopped' }, same).head, 'Stopped: Audit')
})

test("a task's line opens its thread, else the member's chat, and nothing without the member", () => {
  const task = { bot: 'a', task: 't1', title: 'Ship', status: 'done' as const }
  assert.equal(groupTaskTarget(task, [{ id: 't1' }]), 'thread')
  assert.equal(groupTaskTarget(task, [{ id: 't2' }]), 'chat')
  assert.equal(groupTaskTarget(task, undefined), null)
})
