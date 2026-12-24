// The phrases of the interface's catalogs, looked up as the apps' translators do (`L10n.swift`, `L10n.kt`, `l10n.ts`), for
// the checks on interface text: `interface-text.mjs` for the phones, `apps/desktop/tools/interface-text.mjs`.
import { HOLE } from './source-tree.mjs'

/** Every catalog has the same keys (the desktop's catalog test), so one tells which phrases there are. */
export const CATALOG = 'apps/ios/Kit/Sources/CodyncKit/Resources/Languages/zh-Hant.json'

/** Names, units and what a key has printed on it, the same in every language. */
const NAMES = /\b(?:Codync Screen|Codync|Claude Code|Claude|Codex|Gemini CLI|Gemini|Google Antigravity|OpenCode|Grok Build|OpenAI|Composio|Cloudflare|GitHub|1Password|Node\.js|GStreamer|[KMGT]B|pt|GMT|Ctrl)\b/gi

/** Whether there is a word to translate beside what is filled in, addresses, paths and other code, and the names. */
export const worded = (text) => /[A-Za-z]{2}/.test(text.replace(/\{\w*\}|\S*(?:[./@:_]\w|:\/\/)\S*/g, ' ').replaceAll(HOLE, ' ').replace(NAMES, ' '))

/**
 * Whether a text is a sentence, with its period or with a reason to follow (`Couldn't save: …`): one is meant for a person
 * wherever it goes, `Unexpected frame` for a log.
 */
export const sentence = (text) => /^["“‘]?(?:[A-Z]|\u0001)[^]*\s[^]*(?:[^\s=][.!?…]["”’]?|: \u0001)$/.test(text.trim())

/** What the one parameter of a function that gives its text back in another form is called: `messagePreview(text)`. */
export const REWORDED = new Set(['text', 'words', 'line', 'message', 'title', 'label'])

/** What a value that keeps what went wrong is called: `error`, `loadFailure`, `errorMessage`. */
export const KEEPS_FAILURE = /^(?:\w+[EF]|[ef])(?:rror|ailure)(?:Message|Text)?$/

/** A text as a finding quotes it. */
export const quoted = (words) => `"${words.replaceAll(HOLE, '…').replace(/\s+/g, ' ').trim()}"`

/** What a place in a phrase takes: a count is a number and a version a version, everything else any text. */
const PLACES = { count: '[\\d,.]+', unread: '[\\d,.]+', cap: '[\\d,.]+', version: '\\d+(?:\\.\\d+)*(?:-[\\w.]+)?' }
/** The places whose words are translated too. */
const TRANSLATED = new Set(['hint', 'error', 'setup', 'kind', 'when', 'status', 'reason', 'shortcut', 'changes', 'tool'])
/** What a hole can stand for in a phrase: a place, or a few words of it. */
const FILLED = '(?:[^\\s{}]*\\{\\w+\\}[^\\s{}]*|[^\\s{}]*(?: [^\\s{}]+){0,2})'
/** The sentences a text with places (`{name}`, or a hole) can be, each place a group. */
const pattern = (text) => new RegExp(`^${text.split(/(\{\w+\}|\u0001)/).map((part, i) => {
  if (i % 2 === 0) return part.replace(/[\\^$.*+?()[\]{}|]/g, '\\$&')
  return part === HOLE ? FILLED : `(${HOLE}|${PLACES[part.slice(1, -1)] ?? '[^]+?'})`
}).join('')}$`)

export class Phrases {
  /** @param {string} catalog a catalog's JSON */
  constructor(catalog) {
    this.keys = Object.keys(JSON.parse(catalog))
    this.exact = new Set(this.keys.map((key) => key.trim()))
    // A filled-in sentence finds its template when that has enough words of its own.
    this.templates = this.keys.filter((key) => key.includes('{') && key.replace(/\{\w+\}/g, '').length >= 6)
      .map((key) => ({ pattern: pattern(key), places: key.match(/(?<=\{)\w+(?=\})/g) }))
  }

  /**
   * What of a text given to the translator no phrase has, `[]` or the text with what it `said`: one that fills in a
   * `sentence` is looked up as that, for the translator gets no less.
   */
  missing(text) {
    const { words, sentence = words } = text
    return !words.trim() || this.written(sentence.trim()) ? [] : [{ ...text, said: sentence }]
  }

  /** Whether a part of a sentence is part of a phrase. */
  within(part) {
    const words = part.trim()
    return this.keys.some((key) => key.includes(words))
  }

  /** Whether a phrase has these words, or is a template that they fill with nothing left to translate. */
  written(text) {
    if (this.exact.has(text)) return true
    const filled = text.includes(HOLE) && pattern(text)
    if (filled && this.keys.some((key) => filled.test(key))) return true
    return this.templates.some(({ pattern, places }) =>
      pattern.exec(text)?.slice(1).every((value, i) => !worded(value) || (TRANSLATED.has(places[i]) && this.written(value))))
  }
}
