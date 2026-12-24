// The phrases of the interface's catalogs, looked up as the apps' translators do (`L10n.swift`, `L10n.kt`, `l10n.ts`), for
// the checks on interface text: `interface-text.mjs` for the phones, `apps/desktop/tools/interface-text.mjs`.
import { HOLE } from './source-tree.mjs'

/** Every catalog has the same keys (the desktop's catalog test), so one tells which phrases there are. */
export const CATALOG = 'apps/ios/Kit/Sources/CodyncKit/Resources/Languages/zh-Hant.json'

/** Names, units and what a key has printed on it, the same in every language, and each language's own name for itself. */
const NAMES = /\b(?:Codync Screen|Codync|Claude Code|Claude|Codex|Gemini CLI|Gemini|Google Antigravity|OpenCode|Grok Build|OpenAI|Composio|Cloudflare|GitHub|1Password|Node\.js|GStreamer|MCP|[KMGT]B|pt|GMT|Ctrl|esc|tab|alt|Deutsch|Español|Français|Italiano|Português|Brasil)\b/gi

/** Whether there is a word to translate beside what is filled in and the names. */
const lettered = (text) => /[A-Za-z]{2}/.test(text.replaceAll(HOLE, ' ').replace(NAMES, ' '))

/** The same, addresses, paths and other code left out. */
export const worded = (text) => lettered(text.replace(/\{\w*\}|\S*(?:[./@:_]\w|:\/\/)\S*/g, ' '))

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

const ONE_KEY = '[⇧^]*(?:esc|tab|space|[←→↑↓]+|\\S)'
/** Keys as the terminal names them: `esc`, `^k`, `⇧tab`, `←→`, `j/k`, `1–6`. */
const KEY = new RegExp(`^${ONE_KEY}(?:[/–]${ONE_KEY})*$`)

/** A key no English word is, as `a` and `I` are. */
const SURE_KEY = /^(?:[⇧^]*(?:esc|tab|space|[←→↑↓↵]+)|[⇧^]\S+|[b-zB-HJ-Z?[\]/])(?:[/–]\S+)?$/
/** What a key does says so in a word that is no key itself (`tab h l` lists keys). */
const ACTION = /^(?!(?:esc|tab|space|alt\S*)$)\p{L}{2}/u
/** Whether a text is a line of keys: more than one part has a key and what it does, or the only one says that in a few words. */
export const keyLine = (text) => {
  if (/[.!?]$/.test(text.trim())) return false
  const parts = text.split(' · ').map((part) => part.trim().split(' '))
  const led = parts.filter(([key, ...action]) => SURE_KEY.test(key) && action.some((word) => ACTION.test(word)))
  return parts.length > 1 ? led.length > 1 : led.some((words) => words.length <= 4)
}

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
   * `sentence` is looked up as that, for the translator gets no less. In a line of `keys`, each part is.
   */
  missing(text, keys) {
    const { words, sentence = words } = text
    const parts = keys ? sentence.split(' · ').map((part) => this.action(part.trim())) : [sentence.trim()]
    // `on/off` is what a key does, not a path.
    const said = parts.filter((part) => (keys ? lettered : worded)(part) && !this.written(part))
    return words.trim() && said.length ? [{ ...text, said: said.join(' · ') }] : []
  }

  /**
   * The phrase a part of a line of keys is shown by (`keys` in `host/src/tui/l10n.rs`): what its key does, written as on a
   * button (`Close` for `esc close`), or the whole part when it is a phrase or has no key.
   */
  action(part) {
    const [, key, action] = part.match(/^(\S+) ([^]+)$/) ?? []
    return !key || !KEY.test(key) || this.exact.has(part) ? part : action[0].toUpperCase() + action.slice(1)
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
