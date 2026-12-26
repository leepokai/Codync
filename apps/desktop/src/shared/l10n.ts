import jaPhrases from '../../../ios/Kit/Sources/CodyncKit/Resources/Languages/ja.json' with { type: 'json' }
import koPhrases from '../../../ios/Kit/Sources/CodyncKit/Resources/Languages/ko.json' with { type: 'json' }
import frPhrases from '../../../ios/Kit/Sources/CodyncKit/Resources/Languages/fr.json' with { type: 'json' }
import dePhrases from '../../../ios/Kit/Sources/CodyncKit/Resources/Languages/de.json' with { type: 'json' }
import esPhrases from '../../../ios/Kit/Sources/CodyncKit/Resources/Languages/es.json' with { type: 'json' }
import itPhrases from '../../../ios/Kit/Sources/CodyncKit/Resources/Languages/it.json' with { type: 'json' }
import ruPhrases from '../../../ios/Kit/Sources/CodyncKit/Resources/Languages/ru.json' with { type: 'json' }
import ptBRPhrases from '../../../ios/Kit/Sources/CodyncKit/Resources/Languages/pt-BR.json' with { type: 'json' }
import hansPhrases from '../../../ios/Kit/Sources/CodyncKit/Resources/Languages/zh-Hans.json' with { type: 'json' }
import hantPhrases from '../../../ios/Kit/Sources/CodyncKit/Resources/Languages/zh-Hant.json' with { type: 'json' }

/** This app's interface language. `zh` is Simplified, kept so a saved choice still means that. */
export const appLanguages = ['system', 'en', 'zh', 'zh-Hant', 'ja', 'ko', 'fr', 'de', 'es', 'pt-BR', 'ru', 'it'] as const
export type AppLanguage = typeof appLanguages[number]

/** Traditional is its own table. A boolean `true` from older callers means Simplified. */
export type ChineseScript = 'hans' | 'hant'

const hans = hansPhrases as Record<string, string>
const hant = hantPhrases as Record<string, string>

function languageTag(system: string | boolean, fallback = typeof navigator === 'undefined' ? '' : navigator.language): string {
  if (system === true) return 'zh-Hans'
  if (system === false) return 'en'
  return system || fallback
}

/** `zh-Hant`, `zh-TW`, `zh-HK` and `zh-MO` read Traditional. Other Chinese locales read Simplified. */
export function systemScript(language = typeof navigator === 'undefined' ? '' : navigator.language): ChineseScript | null {
  const id = language.toLowerCase().replaceAll('_', '-').split('.')[0] ?? ''
  if (!id.startsWith('zh')) return null
  if (id.includes('hant') || id.includes('-tw') || id.includes('-hk') || id.includes('-mo')) return 'hant'
  return 'hans'
}

export function systemIsChinese(language = typeof navigator === 'undefined' ? '' : navigator.language): boolean {
  return systemScript(language) != null
}

/** The table this choice reads. A boolean `true` from older callers means Simplified. */
export function resolvedScript(preference: AppLanguage, system: string | boolean): ChineseScript | null {
  if (preference === 'zh') return 'hans'
  if (preference === 'zh-Hant') return 'hant'
  if (preference !== 'system') return null
  return systemScript(languageTag(system))
}

export function usesChinese(preference: AppLanguage, system: string | boolean): boolean {
  return resolvedScript(preference, system) != null
}

export function resolvedLanguage(preference: AppLanguage, system: string | boolean): Exclude<AppLanguage, 'system'> {
  if (preference !== 'system' && appLanguages.includes(preference)) return preference
  const tag = languageTag(system).toLowerCase().replaceAll('_', '-').split('.')[0]
  const base = tag.split('-')[0]
  if (base === 'zh') return systemScript(tag) === 'hant' ? 'zh-Hant' : 'zh'
  if (base === 'pt') return 'pt-BR'
  return ['ja', 'ko', 'fr', 'de', 'es', 'ru', 'it'].includes(base) ? base as 'ja' | 'ko' | 'fr' | 'de' | 'es' | 'ru' | 'it' : 'en'
}

const catalogs: Record<Exclude<AppLanguage, 'system'>, Record<string, string>> = {
  en: {}, zh: hans, 'zh-Hant': hant, ja: jaPhrases, ko: koPhrases, fr: frPhrases, de: dePhrases, es: esPhrases, 'pt-BR': ptBRPhrases, ru: ruPhrases, it: itPhrases,
}

/** One piece of a phrase key such as "Runs the official installer on {name}." */
interface Piece { literal?: string; token?: string }

/**
 * Phrase keys that already contain `{token}` slots, longest fixed text first.
 * A filled sentence ("Runs the official installer on this Mac.") matches the key,
 * while only app-owned hints recurse; names and free text stay as written.
 */
const templates: Array<{ key: string; pieces: Piece[]; literal: number; several: boolean }> = [...new Set(Object.values(catalogs).flatMap((catalog) => Object.keys(catalog)))].flatMap((key) => {
  const pieces = parseTemplate(key)
  if (!pieces) return []
  const literal = pieces.reduce((n, piece) => n + (piece.literal?.length ?? 0), 0)
  return literal >= 6 ? [{ key, pieces, literal, several: key.includes('\n') }] : []
}).sort((a, b) => b.literal - a.literal || b.key.length - a.key.length)

function parseTemplate(template: string): Piece[] | undefined {
  const pieces: Piece[] = []
  let rest = template
  while (rest.includes('{')) {
    const open = rest.indexOf('{')
    if (open > 0) pieces.push({ literal: rest.slice(0, open) })
    const close = rest.indexOf('}', open)
    if (close < 0) return undefined
    const token = rest.slice(open, close + 1)
    const name = token.slice(1, -1)
    if (name.length === 0 || !/^[A-Za-z0-9]+$/.test(name) || pieces.at(-1)?.token) return undefined
    pieces.push({ token })
    rest = rest.slice(close + 1)
  }
  if (rest.length > 0) pieces.push({ literal: rest })
  return pieces.some((piece) => piece.token) ? pieces : undefined
}

function hit(key: string, primary: Record<string, string>, fallback: Record<string, string>): string | undefined {
  // Own keys only: a catalog is a plain object, so `constructor` must not find Object's.
  return Object.hasOwn(primary, key) ? primary[key] : Object.hasOwn(fallback, key) ? fallback[key] : undefined
}

const localizableSlots = new Set(['{hint}', '{error}', '{setup}', '{kind}', '{when}', '{status}', '{reason}', '{shortcut}', '{changes}', '{tool}'])
/** Slots that only ever hold a number, so free text ("…the host service isn't installed") never fills "{count} installed". */
const numericSlots = new Set(['{count}', '{unread}', '{cap}'])
/** A version slot holds only a version ("2.47.0", "2.47.0-dev"), so "You have reached your limit." never fills "You have {version}.". */
const versionShape = /^\d+(\.\d+)*(-[\w.]+)?$/

function fill(text: string, pieces: Piece[], translation: string, primary: Record<string, string>, fallback: Record<string, string>, depth: number): string | undefined {
  let pos = 0
  const caps = new Map<string, string>()
  for (let i = 0; i < pieces.length; i++) {
    const piece = pieces[i]
    if (piece.literal !== undefined) {
      if (!text.startsWith(piece.literal, pos)) return undefined
      pos += piece.literal.length
      continue
    }
    const token = piece.token ?? ''
    const next = pieces[i + 1]?.literal
    const end = next === undefined ? text.length : text.indexOf(next, pos)
    if (end < 0 || end === pos) return undefined
    const value = text.slice(pos, end)
    if (numericSlots.has(token) && !/^[\d,.]+$/.test(value)) return undefined
    if (token === '{version}' && !versionShape.test(value)) return undefined
    caps.set(token, value)
    pos = end
  }
  if (pos !== text.length) return undefined
  for (const [token, value] of caps) {
    // Only app-owned UI slots translate recursively; names and free text stay verbatim.
    if (localizableSlots.has(token)) caps.set(token, slot(value, primary, fallback, depth + 1) ?? value)
  }
  return translation.replace(/\{[A-Za-z0-9]+\}/g, (token) => caps.get(token) ?? token)
}

/**
 * A text's own phrase, or the `{token}` phrase the host or a view filled in to make it. Only a phrase of several lines
 * makes a text of several: what follows any other on the next line is another sentence.
 */
function whole(text: string, primary: Record<string, string>, fallback: Record<string, string>, depth: number): string | undefined {
  const own = hit(text, primary, fallback)
  if (own !== undefined || depth === 3) return own
  const several = text.includes('\n')
  for (const template of templates) {
    const translation = template.several === several ? hit(template.key, primary, fallback) : undefined
    const filled = translation ? fill(text, template.pieces, translation, primary, fallback, depth) : undefined
    if (filled) return filled
  }
  return undefined
}

/** How many lines of a text are looked up one by one: what has more is an agent's words or a program's output. */
const LINES = 40

/**
 * The phrase of a text: its own, or its lines' one by one, until a phrase of several lines has all that is left
 * (`Instructions:\n{text}`). What fills an app-owned slot is looked up the same way, two slots deep (`depth`).
 */
function phrase(text: string, primary: Record<string, string>, fallback: Record<string, string>, depth = 0): string | undefined {
  const shown: string[] = []
  let known = false
  for (let rest = text; ;) {
    const left = whole(rest, primary, fallback, depth)
    const end = left === undefined && shown.length < LINES ? rest.indexOf('\n') : -1
    if (end < 0) return known || left !== undefined ? [...shown, left ?? rest].join('\n') : undefined
    const line = rest.slice(0, end)
    const said = whole(line, primary, fallback, depth)
    known ||= said !== undefined
    shown.push(said ?? line)
    rest = rest.slice(end + 1)
  }
}

/** What fills an app-owned slot: a list of phrases is translated item by item ("Name, Model"), anything else as a text. */
function slot(value: string, primary: Record<string, string>, fallback: Record<string, string>, depth: number): string | undefined {
  for (const separator of ['; ', ', ']) {
    if (!value.includes(separator)) continue
    const said: string[] = []
    // The first that is no phrase ends it: a long text of someone's is no list.
    const all = value.split(separator).every((item) => {
      const phrase = whole(item, primary, fallback, depth)
      return phrase !== undefined && said.push(phrase)
    })
    if (all) return said.join(separator)
  }
  return phrase(value, primary, fallback, depth)
}

/** Exact chrome phrases, including a label whose JSX kept the surrounding spaces. */
export function translate(text: string, preference: AppLanguage, system: string | boolean = 'en'): string {
  const language = resolvedLanguage(preference, system)
  if (language === 'en') return text
  const primary = catalogs[language]
  const fallback = language === 'zh-Hant' ? hans : {}
  const direct = phrase(text, primary, fallback)
  if (direct) return direct
  const trimmed = text.trim()
  return trimmed === text ? text : (phrase(trimmed, primary, fallback) ?? text)
}

/** The Settings choice without the window: the `appLanguage` pref is stored under this key. `system` outside a window. */
export function savedLanguage(): AppLanguage {
  try {
    const raw = localStorage.getItem('appLanguage')
    return raw === null ? 'system' : JSON.parse(raw) as AppLanguage
  } catch {
    return 'system'
  }
}

/** The computer's language tag (`en-GB`); `en` outside a window. */
export const systemLanguage = () => (typeof navigator === 'undefined' ? 'en' : navigator.language)

/** The `Intl` locale for dates and units: the system's own when the app shows that language, else the chosen one with the system's region and its 12- or 24-hour clock. */
export function intlLocale(preference: AppLanguage, system: string): string {
  const language = resolvedLanguage(preference, system)
  if (language === resolvedLanguage('system', system) && system.toLowerCase().split(/[-_]/)[0] === language.split('-')[0]) return system
  const chosen = new Intl.Locale(language === 'zh' ? 'zh-Hans' : language)
  const { hourCycle } = new Intl.DateTimeFormat(system, { hour: 'numeric' }).resolvedOptions()
  return new Intl.Locale(chosen, { region: chosen.region ?? new Intl.Locale(system).maximize().region, hourCycle }).toString()
}

/** "resets 3h 20m" / "resets in 2d 6h". Compact times become "3小时20分后重置". */
export function resetLine(raw: string, preference: AppLanguage, system: string | boolean = 'en'): string {
  const time = raw.startsWith('resets in ') ? raw.slice('resets in '.length) : raw.startsWith('resets ') ? raw.slice('resets '.length) : null
  if (time == null) return translate(raw, preference, system)
  const language = resolvedLanguage(preference, system)
  if (language === 'en') return raw
  if (language !== 'zh' && language !== 'zh-Hant') {
    return /^[0-9]+[dhm]( [0-9]+[dhm])*$/.test(time)
      ? translate('resets in {time}', preference, system).replaceAll('{time}', time)
      : `${translate('resets', preference, system)} ${time}`
  }
  const spoken = compactTime(time, (key) => translate(key, preference, system))
  return spoken ? spoken + translate('after reset', preference, system) : `${translate('resets', preference, system)} ${time}`
}

function compactTime(time: string, tr: (key: string) => string): string | null {
  let spoken = ''
  let matched = false
  for (const token of time.split(' ')) {
    const unit = token.at(-1)
    const n = Number(token.slice(0, -1))
    if (!unit || token.length < 2 || !Number.isInteger(n)) return null
    const word = unit === 'd' ? tr('day unit') : unit === 'h' ? tr('hour unit') : unit === 'm' ? tr('minute unit') : null
    if (!word) return null
    matched = true
    if (n === 0) continue
    spoken += `${n}${word}`
  }
  if (!matched) return null
  return spoken || `0${tr('minute unit')}`
}

const nativeNames: Record<Exclude<AppLanguage, 'system'>, string> = {
  en: 'English', zh: '简体中文', 'zh-Hant': '繁體中文', ja: '日本語', ko: '한국어', fr: 'Français', de: 'Deutsch', es: 'Español', 'pt-BR': 'Português (Brasil)', ru: 'Русский', it: 'Italiano',
}

export function languageTitle(language: AppLanguage, preference: AppLanguage, system: string | boolean): string {
  return language === 'system' ? translate('Follow system', preference, system) : nativeNames[language]
}
