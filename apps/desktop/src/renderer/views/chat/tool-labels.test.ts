import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { Entry, EntryData, ToolIconKind } from '@shared/models'
import { runMark, toolComputer, toolParams, toolSymbol, toolTitle } from './tool-labels.ts'

test('each kind of tool call draws the symbol its feature uses', () => {
  assert.equal(toolSymbol('workflow'), 'flowchart')
  assert.equal(toolSymbol('network'), 'codync.network')
  assert.equal(toolSymbol('bot'), 'bot')
  assert.equal(toolSymbol('mcp'), 'point.3.connected.trianglepath.dotted')
  assert.equal(toolSymbol('fromANewerHost' as ToolIconKind), 'point.3.connected.trianglepath.dotted')
})

test('a labeled call reads as its sentence, translated; an unlabeled one keeps its title', () => {
  const labeled: EntryData = { title: 'mcp__chat__add_task', tool: { server: 'chat', name: 'add_task', title: 'Add task: Fix login', icon: 'task' } }
  assert.equal(toolTitle(labeled, (s) => s.replace('Add task: ', '開 task：')), '開 task：Fix login')
  assert.equal(toolTitle({ title: 'ls -la' }, (s) => s), null)
})

test('arguments become name and value rows', () => {
  assert.deepEqual(toolParams({ input: { title: 'Fix', n: 2, apiKey: '••••' } }), [['title', 'Fix'], ['n', '2'], ['apiKey', '••••']])
  assert.equal(toolParams({ input: {} }), null)
  // An approval card's whole arguments, and none when its command says it all.
  assert.deepEqual(toolParams({ input: { body: 'cut…' }, arguments: { body: 'all of it' } }), [['body', 'all of it']])
  assert.equal(toolParams({ input: { command: 'ls' }, arguments: {} }), null)
  assert.equal(toolParams({}), null)
})

test('a folded run draws a mark only when every call shares it', () => {
  const entry = (icon: ToolIconKind, site?: string) => ({ data: { tool: { server: 's', name: 'n', title: 't', icon, site } } }) as unknown as Entry
  const github = entry('mcp', 'github.com')
  assert.equal(runMark([github, entry('mcp', 'github.com')]), github.data)
  assert.equal(runMark([entry('mcp', 'github.com'), entry('mcp', 'notion.so')]), null)
  assert.equal(runMark([entry('task'), entry('workflow')]), null)
  assert.equal(runMark([{ data: { title: 'ls' } } as unknown as Entry]), null)
})

test('a remote tool names the computer it ran on; any other call names none', () => {
  const remote = (input: Record<string, unknown>): EntryData => ({ tool: { server: 'remote', name: 'remote_bash', title: 'Remote · Remote bash', icon: 'mcp' }, input })
  assert.equal(toolComputer(remote({ computer: ' vps ', command: 'ls' })), 'vps')
  assert.equal(toolComputer(remote({ command: 'ls' })), null)
  assert.equal(toolComputer(remote({ computer: '' })), null)
  assert.equal(toolComputer({ tool: { server: 'chat', name: 'add_task', title: 'Add task', icon: 'task' }, input: { computer: 'vps' } }), null)
  assert.equal(toolComputer({ title: 'ls', input: { computer: 'vps' } }), null)
})
