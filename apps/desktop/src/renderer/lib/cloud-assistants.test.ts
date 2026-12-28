import assert from 'node:assert/strict'
import { test } from 'node:test'
import { assistantDetail } from './cloud-assistants.ts'

test('a cloud assistant shows its address and the domain it comes from, never its label alone', () => {
  const a = { clientId: 'https://chatgpt.com/c.json', address: 'chatgpt', label: 'ChatGPT', domain: 'chatgpt.com', lastSeenAt: 1 }
  assert.equal(assistantDetail(a), 'chatgpt@cloud · chatgpt.com')
  assert.equal(assistantDetail({ ...a, address: 'assistant', domain: null }), 'assistant@cloud')
})
