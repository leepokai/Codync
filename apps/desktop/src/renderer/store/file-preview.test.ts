import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { SharedFile } from '@shared/models'
import { previewContent } from './file-preview.ts'

const file = (preview: 'pdf' | 'text') => ({ id: 'f', name: 'x', size: 1, sha256: '', preview }) as SharedFile
const bytes = (text: string) => new TextEncoder().encode(text)

test('a preview shows only content that is what its kind says', () => {
  assert.equal(previewContent(file('pdf'), bytes('%PDF-1.7 ...')).kind, 'pdf')
  assert.equal(previewContent(file('pdf'), bytes('<html>')).kind, 'failed')
  assert.deepEqual(previewContent(file('text'), bytes('<script>x</script>')), { kind: 'text', text: '<script>x</script>' })
  assert.equal(previewContent(file('text'), new Uint8Array([0xff, 0xfe, 0x00])).kind, 'failed')
})
