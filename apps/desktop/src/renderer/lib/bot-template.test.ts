import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { BotDraft } from '@shared/models'
import { encodeTemplate } from './bot-template.ts'

test('a template keeps the setup, not the bot identity, fallbacks, Thread settings, who reaches it or its login profile', () => {
  const encoded = encodeTemplate({
    id: 'b1', name: 'Reviewer', description: '', avatarColor: 'red', avatarShape: 'blob', backend: 'claude',
    cwd: '/src', mode: 'plan', model: null, pinned: true, fallbacks: [], offeredToNetwork: false, reachableByAssistants: false, loginProfile: 'a1',
    threadAgent: { backend: 'codex', model: null, modelOptions: {} }, threadFallbacks: [],
  })
  assert.equal(
    encoded,
    '{\n  "avatarColor" : "red",\n  "avatarShape" : "blob",\n  "backend" : "claude",\n  "cwd" : "/src",\n  "description" : "",\n  "mode" : "plan",\n  "name" : "Reviewer"\n}',
  )
})

test('a template keeps an Unlimited Threads at once as null, and leaves out a setting the host lacks', () => {
  const base: BotDraft = {
    id: 'b1', name: 'R', description: '', avatarColor: 'red', avatarShape: 'blob', backend: 'claude',
    cwd: '/src', model: null, pinned: false, fallbacks: [],
  }
  assert.match(encodeTemplate({ ...base, maxTaskHops: null }), /"maxTaskHops" : null/)
  assert.match(encodeTemplate({ ...base, maxTaskHops: 256 }), /"maxTaskHops" : 256/)
  assert.doesNotMatch(encodeTemplate({ ...base, maxTaskHops: undefined }), /maxTaskHops/)
  assert.match(encodeTemplate({ ...base, maxThreads: null }), /"maxThreads" : null/)
  assert.match(encodeTemplate({ ...base, maxThreads: 4 }), /"maxThreads" : 4/)
  assert.doesNotMatch(encodeTemplate({ ...base, maxThreads: undefined }), /maxThreads/)
})
