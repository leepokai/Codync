import type { Event, Session } from 'electron'
import type { AnalyticsEvent } from '../shared/analytics'

/** The part of a session its spelling dictionary needs. */
export type SpellingSession = Pick<Session, 'getSpellCheckerLanguages' | 'setSpellCheckerLanguages'> & {
  on(event: 'spellcheck-dictionary-download-failure' | 'spellcheck-dictionary-download-success', listener: (event: Event, language: string) => void): unknown
}

const FIRST_WAIT = 30_000
const LONGEST_WAIT = 30 * 60_000

/**
 * Downloads the spelling dictionary again after a failed try, waiting longer each time. Linux has none of its own, and
 * Chromium tries once per run: an app that started offline marked no misspelled word until it was opened again. macOS
 * and Windows check with the system's dictionary.
 */
export function keepSpellingDictionary(session: SpellingSession, track: (event: AnalyticsEvent) => void) {
  let wait = FIRST_WAIT
  let timer: NodeJS.Timeout | null = null
  const missing = new Set<string>()
  session.on('spellcheck-dictionary-download-failure', (_event, language) => {
    if (!missing.size) track({ event: 'spelling_dictionary_download', outcome: 'failed' })
    missing.add(language)
    // Each language fails on its own: one new try covers them all.
    if (timer) return
    timer = setTimeout(() => {
      timer = null
      // Only a changed list has Chromium load the dictionaries again.
      const languages = session.getSpellCheckerLanguages()
      session.setSpellCheckerLanguages([])
      session.setSpellCheckerLanguages(languages)
    }, wait)
    wait = Math.min(wait * 2, LONGEST_WAIT)
  })
  session.on('spellcheck-dictionary-download-success', (_event, language) => {
    if (!missing.delete(language) || missing.size) return
    wait = FIRST_WAIT
    track({ event: 'spelling_dictionary_download', outcome: 'recovered' })
  })
}
