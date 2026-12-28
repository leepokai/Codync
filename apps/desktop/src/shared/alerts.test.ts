import assert from 'node:assert/strict'
import { test } from 'node:test'
import { alertShows, parseAlert, shownAlert } from './alerts.ts'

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

test("an alert says Codync's own words in the app's language, and a bot's as it wrote them", () => {
  const tr = (text: string) => ({ 'Finished.': '已完成。', 'Builder needs you': 'Builder 需要你' })[text] ?? text
  const shown = (raw: object) => {
    const alert = parseAlert({ botId: 'b', kind: 'done', body: 'Finished.', ...raw })
    assert.ok(alert)
    const { title, body } = shownAlert(alert, tr)
    return [title, body]
  }
  assert.deepEqual(shown({ title: 'Builder', ours: ['body'] }), ['Builder', '已完成。'])
  assert.deepEqual(shown({ title: 'Builder needs you', ours: ['title'] }), ['Builder 需要你', 'Finished.'])
  assert.deepEqual(shown({ title: 'Builder needs you' }), ['Builder needs you', 'Finished.'], 'an older host does not say')
})
