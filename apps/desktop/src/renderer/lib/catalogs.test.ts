import assert from 'node:assert/strict'
import { test } from 'node:test'
import { readdirSync, readFileSync, statSync } from 'node:fs'
import { announcements, phrases } from './whats-new.ts'

const directory = new URL('../../../../ios/Kit/Sources/CodyncKit/Resources/Languages/', import.meta.url)
const languages = readdirSync(directory).filter((name) => name.endsWith('.json')).map((name) => name.slice(0, -'.json'.length))
const text = (language: string): string => readFileSync(new URL(`${language}.json`, directory), 'utf8')
const read = (language: string): Record<string, string> => JSON.parse(text(language))

/** Every key the file spells out, in order, including a repeat a parser would drop. */
const spelledKeys = (text: string): string[] => {
  const keys: string[] = []
  let at = text.indexOf('{') + 1
  while (at > 0 && at < text.length) {
    while (at < text.length && /[\s,]/.test(text[at])) at++
    if (text[at] !== '"') return keys
    const starts = at
    at++
    while (at < text.length && text[at] !== '"') at += text[at] === '\\' ? 2 : 1
    keys.push(JSON.parse(text.slice(starts, at + 1)) as string)
    at = text.indexOf(':', at) + 1
    while (at < text.length && /\s/.test(text[at])) at++
    if (text[at] !== '"') throw new Error('a catalog value is not a string')
    at++
    while (at < text.length && text[at] !== '"') at += text[at] === '\\' ? 2 : 1
    at++
  }
  return keys
}

test('no catalog spells a key twice, so a translation is never dropped', () => {
  for (const locale of languages) {
    const keys = spelledKeys(text(locale))
    const repeated = keys.filter((key, index) => keys.indexOf(key) !== index)
    assert.deepEqual(repeated, [], `${locale}: the last one wins, so "${repeated.at(-1) ?? ''}" loses its other translation`)
  }
})

test('all shipped catalogs have the same keys and preserve interpolation tokens', () => {
  const source = read('zh-Hans')
  for (const locale of languages.filter((language) => language !== 'zh-Hans')) {
    const catalog = read(locale)
    assert.equal(catalog.English, "English", `${locale}: English keeps its native name in language menus`)
    assert.deepEqual(Object.keys(catalog).sort(), Object.keys(source).sort(), locale)
    for (const [key, value] of Object.entries(catalog)) {
      assert.ok(value.trim(), `${locale}: ${key}`)
      assert.deepEqual((value.match(/\{[A-Za-z0-9]+\}/g) ?? []).sort(), (key.match(/\{[A-Za-z0-9]+\}/g) ?? []).sort(), `${locale}: ${key}`)
      assert.equal((value.match(/%d/g) ?? []).length, (key.match(/%d/g) ?? []).length, `${locale}: ${key} (%d)`)
      assert.doesNotMatch(value, /ZXQ\d|QXZ/, `${locale}: ${key}`)
    }
  }
})

/** What the languages without Latin letters are written in. */
const SCRIPTS: Record<string, RegExp> = { ja: /[\p{sc=Hira}\p{sc=Kana}\p{sc=Han}]/u, ko: /\p{sc=Hang}/u, ru: /\p{sc=Cyrl}/u, 'zh-Hans': /\p{sc=Han}/u, 'zh-Hant': /\p{sc=Han}/u }
/** Names, units and what is typed, which a language may keep in Latin letters. */
const KEPT = new Set([
  'Apple', 'English', 'Google', 'Linux', 'Mac', 'Anthropic Console', 'Codync Cloud', 'Codync Screen', 'Dynamic Island', 'Live Activity', 'Secret Service',
  'App', 'Artifact', 'Bot', 'CLI', 'Cron', 'Dev servers', 'Event box', 'Git repository', 'OK', 'Pull request #{number}, {status}', 'Regex', 'Shell', 'Threads', 'URL', 'Webhook',
  'API_KEY=…', 'Authorization: Bearer …', 'Zero KB', '{count} tokens', '{count} / 2,000 tokens',
])

test('a translation is in its own language: none is left in English, or in the language of another catalog', () => {
  const left = Object.entries(SCRIPTS).flatMap(([locale, script]) => Object.entries(read(locale))
    .filter(([key, value]) => /[a-z]{2}/i.test(value.replace(/\{\w+\}/g, '')) && !script.test(value) && !KEPT.has(key))
    .map(([key, value]) => `${locale}: ${key} → ${value}`))
  assert.deepEqual(left, [], 'translate these, or add the phrase to KEPT when it is a name')
})

test('a translation keeps no English words, except a name and what is typed as it stands', () => {
  // The message is sent to an assistant as it is, so every language quotes it in English.
  const kept = new Set(['Send it: “Export my agents for Codync”'])
  // Among Latin letters a word tells only when no other language has it; elsewhere three in a row do.
  const latin = /\b(?:the|and|your|you|with|this|that|until|which|isn't|can't|couldn't)\b/
  const others = /(?<![\w/.-])[a-z']+ [a-z']+ [a-z']+(?![\w/.-])/
  const left = languages.flatMap((locale) => Object.entries(read(locale))
    .filter(([key, value]) => !kept.has(key) && (locale in SCRIPTS ? others : latin).test(value.replace(/`[^`]*`|\{\w+\}/g, '·')))
    .map(([key, value]) => `${locale}: ${key} → ${value}`))
  assert.deepEqual(left, [], 'translate the words that are left in English')
})

test('a translation that names a control calls it what the app shows on it', () => {
  const wrong = languages.flatMap((locale) => {
    const catalog = read(locale)
    const plain = (text: string): string => text.replace(/…$/, '').toLowerCase()
    return Object.entries(catalog).flatMap(([key, value]) => [...key.matchAll(/[“"]([^“”"{}]+)[”"]/g)].flatMap(([, name]) => {
      const shown = catalog[name] ?? catalog[`${name}…`]
      return !shown || value.toLowerCase().includes(plain(shown)) ? [] : [`${locale}: ${key} → ${value} (the app shows “${shown}”)`]
    }))
  })
  assert.deepEqual(wrong, [], 'use the name the app shows, so people find it')
})

test("every What's new phrase is translated in every catalog, and the clips beside the file are the ones it names, each under 300 KB", () => {
  const folder = new URL('../../../CodyncUI/Resources/Announcements/', directory)
  const clips = readdirSync(folder).filter((name) => name.endsWith('.mp4'))
  // Every app ships the whole folder: a clip no feature names is dead weight in all of them.
  assert.deepEqual(clips.sort(), announcements.flatMap((a) => a.features ?? []).flatMap((f) => (f.media ? `${f.media}.mp4` : [])).sort())
  for (const clip of clips) assert.ok(statSync(new URL(clip, folder)).size < 300_000, clip)
  for (const locale of languages) {
    const catalog = read(locale)
    for (const note of phrases(announcements)) assert.ok(Object.hasOwn(catalog, note), `${locale}: ${note}`)
  }
})

// The desktop's and the phones' own text is held to the catalogs by their lint rules: interface/text here,
// interface-text in tools/repo-lint.mjs (docs/guides/localization.md#what-is-checked).
test('every literal phrase the terminal app translates has a catalog entry (#488)', () => {
  const root = new URL('../../../../../host/src/tui/', import.meta.url)
  const catalog = read('zh-Hans')
  const missing: string[] = []
  for (const path of readdirSync(root, { recursive: true, encoding: 'utf8' }).filter((path) => path.endsWith('.rs') && !/Tests?\b|_tests\.rs$/.test(path))) {
    for (const [, literal] of readFileSync(new URL(path, root), 'utf8').matchAll(/\btr\("((?:\\.|[^"\\\n])+)"\)/g)) {
      // No words to translate: a bullet, a cron line, the product name.
      if (!/[a-z]/.test(literal) || literal === 'Codync') continue
      const key = literal.replace(/\\(.)/g, (_, char: string) => (char === 'n' ? '\n' : char))
      // The terminal retries a miss trimmed.
      if (!Object.hasOwn(catalog, key) && !Object.hasOwn(catalog, key.trim())) missing.push(`${path}: ${key}`)
    }
  }
  assert.deepEqual(missing.sort(), [])
})
