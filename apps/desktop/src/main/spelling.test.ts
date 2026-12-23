import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { AnalyticsEvent } from '../shared/analytics.ts'
import { keepSpellingDictionary, type SpellingSession } from './spelling.ts'

/** A session that, like Chromium, downloads its dictionaries only when its list of languages changes. */
function fakeSession(languages: string[]) {
  const listeners = new Map<string, () => void>()
  let online = false
  let downloads = 0
  const download = () => {
    for (const _ of languages) {
      downloads++
      listeners.get(`spellcheck-dictionary-download-${online ? 'success' : 'failure'}`)?.()
    }
  }
  const session: SpellingSession = {
    getSpellCheckerLanguages: () => [...languages],
    setSpellCheckerLanguages: (next) => {
      if (next.join() === languages.join()) return
      languages = [...next]
      download()
    },
    on: (event, listener) => listeners.set(event, listener),
  }
  return { session, download, connect: () => (online = true), downloads: () => downloads }
}

test('a dictionary that could not be downloaded is tried again, less and less often, until it is there', (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const app = fakeSession(['en-US'])
  const events: AnalyticsEvent[] = []
  keepSpellingDictionary(app.session, (event) => events.push(event))
  app.download()
  assert.equal(app.downloads(), 1)

  t.mock.timers.tick(30_000)
  assert.equal(app.downloads(), 2)
  t.mock.timers.tick(30_000)
  assert.equal(app.downloads(), 2, 'the second wait is longer')
  app.connect()
  t.mock.timers.tick(30_000)
  assert.equal(app.downloads(), 3)
  assert.deepEqual(app.session.getSpellCheckerLanguages(), ['en-US'], 'the languages stay as they were')

  t.mock.timers.tick(24 * 60 * 60_000)
  assert.equal(app.downloads(), 3, 'nothing more to download')
  assert.deepEqual(events.map((e) => 'outcome' in e && e.outcome), ['failed', 'recovered'])
})

test('two languages that fail together are tried again once', (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const app = fakeSession(['en-US', 'fr-FR'])
  keepSpellingDictionary(app.session, () => {})
  app.download()
  t.mock.timers.tick(30_000)
  assert.equal(app.downloads(), 4)
  assert.deepEqual(app.session.getSpellCheckerLanguages(), ['en-US', 'fr-FR'])
})
