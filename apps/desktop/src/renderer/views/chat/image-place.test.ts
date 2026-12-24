import assert from 'node:assert/strict'
import { test } from 'node:test'
import { thumbnailPlace } from './image-place.ts'

const picture = (width?: number, height?: number) => ({ id: 'p', name: 'chart.png', size: 1, width, height })

test('a picture has its place in the chat before it is read', () => {
  assert.deepEqual(thumbnailPlace(picture(440, 220)), { width: 220, height: 110 })
  assert.deepEqual(thumbnailPlace(picture(560, 1120)), { width: 140, height: 280 })
  assert.deepEqual(thumbnailPlace(picture(40, 30)), { width: 40, height: 30 }, 'a small one is not grown')
  assert.equal(thumbnailPlace(picture()), null, 'an older computer says no size')
})
