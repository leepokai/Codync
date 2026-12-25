import assert from 'node:assert/strict'
import { test } from 'node:test'
import { VoiceTrack } from './voice-track.ts'

test('a bar is the loudest moment of its time, the newest first', () => {
  const track = new VoiceTrack()
  assert.equal(track.advance(0, 0), 0)
  track.advance(30, 0.8)
  assert.equal(track.advance(60, 0.2), 0.6)
  track.advance(110, 0.2)
  track.advance(210, 0.2)
  assert.deepEqual([0, 1, 2].map((i) => track.loudness(i)), [0, 1, 0])
})

test('after a while out of sight it goes on from there', () => {
  const track = new VoiceTrack()
  track.advance(0, 0.8)
  assert.equal(track.advance(60_000, 0.8), 0)
  assert.equal(track.loudness(0), 0)
})
