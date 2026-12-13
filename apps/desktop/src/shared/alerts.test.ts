import assert from 'node:assert/strict'
import { test } from 'node:test'
import { alertShows, parseAlert } from './alerts.ts'

test('an alert shows when its host rings this level, and every one does from a host before levels', () => {
  const alert = parseAlert({ botId: 'b', kind: 'done', title: 't', body: '', rings: ['all'] })
  assert.ok(alert)
  assert.equal(alertShows('all', alert.rings), true)
  assert.equal(alertShows('important', alert.rings), false)
  assert.equal(alertShows('off', alert.rings), false)
  const old = parseAlert({ botId: 'b', kind: 'done', title: 't' })
  assert.equal(alertShows('needed', old?.rings), true)
  assert.equal(alertShows('off', old?.rings), false)
})
