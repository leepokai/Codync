import assert from 'node:assert/strict'
import { test, type TestContext } from 'node:test'
import type { Event } from 'electron'
import { keepSpellingDictionary, type SpellingSession } from './spelling.ts'

/**
 * An app that started with `languages`, of which `unreachable` can't be downloaded. Like Chromium, it downloads the
 * dictionaries it doesn't have yet, and only when its list of languages changes. `tries` and `outcomes` note each
 * download and event.
 */
function startApp(t: TestContext, languages: string[], unreachable: string[]) {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const listeners = new Map<string, (event: Event, language: string) => void>()
  const blocked = new Set(unreachable)
  const onDisk = new Set<string>()
  const tries: string[] = []
  const outcomes: string[] = []
  const load = () => {
    for (const language of languages.filter((each) => !onDisk.has(each))) {
      tries.push(language)
      if (!blocked.has(language)) onDisk.add(language)
      listeners.get(`spellcheck-dictionary-download-${blocked.has(language) ? 'failure' : 'success'}`)?.({} as Event, language)
    }
  }
  const session: SpellingSession = {
    getSpellCheckerLanguages: () => [...languages],
    setSpellCheckerLanguages: (next) => {
      if (next.join() === languages.join()) return
      languages = [...next]
      load()
    },
    on: (event, listener) => listeners.set(event, listener),
  }
  keepSpellingDictionary(session, (event) => {
    if (event.event === 'spelling_dictionary_download') outcomes.push(event.outcome)
  })
  load()
  return { session, tries, outcomes, reach: (language: string) => blocked.delete(language) }
}

test('a dictionary that could not be downloaded is tried again, less and less often, until it is there', (t) => {
  const app = startApp(t, ['en-US'], ['en-US'])
  assert.equal(app.tries.length, 1)

  t.mock.timers.tick(30_000)
  assert.equal(app.tries.length, 2)
  t.mock.timers.tick(30_000)
  assert.equal(app.tries.length, 2, 'the second wait is longer')
  app.reach('en-US')
  t.mock.timers.tick(30_000)
  assert.equal(app.tries.length, 3)
  assert.deepEqual(app.session.getSpellCheckerLanguages(), ['en-US'], 'the languages stay as they were')

  t.mock.timers.tick(24 * 60 * 60_000)
  assert.equal(app.tries.length, 3, 'nothing more to download')
  assert.deepEqual(app.outcomes, ['failed', 'recovered'])
})

test('two languages that fail together are tried again once', (t) => {
  const app = startApp(t, ['en-US', 'fr-FR'], ['en-US', 'fr-FR'])
  t.mock.timers.tick(30_000)
  assert.deepEqual(app.tries, ['en-US', 'fr-FR', 'en-US', 'fr-FR'])
  assert.deepEqual(app.outcomes, ['failed'])
})

test('a language that is downloaded does not count for one that still fails', (t) => {
  const app = startApp(t, ['en-US', 'fr-FR'], ['en-US'])
  assert.deepEqual(app.outcomes, ['failed'], 'fr-FR came right after en-US failed')

  t.mock.timers.tick(30_000)
  t.mock.timers.tick(30_000)
  assert.deepEqual(app.tries, ['en-US', 'fr-FR', 'en-US'], 'the second wait is longer all the same')
  app.reach('en-US')
  t.mock.timers.tick(30_000)
  assert.deepEqual(app.tries, ['en-US', 'fr-FR', 'en-US', 'en-US'])
  assert.deepEqual(app.outcomes, ['failed', 'recovered'])
})

test('two languages that both fail have recovered once the last one is there', (t) => {
  const app = startApp(t, ['en-US', 'fr-FR'], ['en-US', 'fr-FR'])
  app.reach('fr-FR')
  t.mock.timers.tick(30_000)
  assert.deepEqual(app.outcomes, ['failed'])
  app.reach('en-US')
  t.mock.timers.tick(60_000)
  assert.deepEqual(app.outcomes, ['failed', 'recovered'])
})

test('an app that gets its dictionary at the first try reports nothing', (t) => {
  const app = startApp(t, ['en-US'], [])
  t.mock.timers.tick(24 * 60 * 60_000)
  assert.deepEqual(app.tries, ['en-US'])
  assert.deepEqual(app.outcomes, [])
})
