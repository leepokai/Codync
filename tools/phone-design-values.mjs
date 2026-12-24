#!/usr/bin/env node
// The design's values on the phones (docs/design/visual-language.md): in the Swift and Kotlin sources a padding, margin
// or gap is a step of `Space`, a corner one of `Radius`, a text's size a text style and a color one of `Palette`, never
// a number or a color of its own. Read from the text, without a build, so repo-lint checks it on every pull request and
// before each commit (SwiftLint and detekt run later, and their rules can't work out which token is meant).
//
//   node tools/phone-design-values.mjs [--fix]    --fix writes each number that a token holds as that token
import { execFileSync } from 'node:child_process'
import { readFileSync, realpathSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { argumentEnd, closing, code } from './source-text.mjs'

/** What each phone is written in: where its sources and its tokens are, and how it says a length, a style and a color. */
export const PHONES = {
  swift: {
    files: ['apps/ios/App/**/*.swift', 'apps/ios/Kit/Sources/**/*.swift', 'apps/ios/Share/**/*.swift', 'apps/ios/Views/**/*.swift', 'apps/ios/Widgets/**/*.swift'],
    tokens: 'apps/ios/Kit/Sources/CodyncKit/Design/DesignValues.swift',
    token: /static let (\w+): CGFloat = ([\d.]+)/g,
    unit: '',
    // `[pattern, …]`: what follows the match, to the end of that argument or up to the closing parenthesis, is a length.
    space: [
      /\.(?:padding|safeAreaPadding|contentMargins|listRowSpacing|listSectionSpacing)\(/g,
      /\b(?:NSDirectional|UI)?EdgeInsets\(/g,
      /\bSpacer\((?:minLength:)?[^()]*\)\s*\.frame\(/g,
      /\b(?:minLength|\w*(?:[sS]pacing|[gG]ap|[pP]adding|[iI]nset|[mM]argin|[iI]ndent))\s*:(?!:)/g,
      /\b(?:let|var)\s+\w*(?:[sS]pacing|[gG]ap|[pP]adding|[iI]nset|[mM]argin|[iI]ndent)\s*=(?!=)/g,
    ],
    radius: [
      /\.cornerRadius\(/g,
      /\bRectangleCornerRadii\(/g,
      /\b\w*(?:[cC]ornerRadius|[cC]orner|LeadingRadius|TrailingRadius)\s*:(?!:)/g,
      /\b(?:let|var)\s+\w*(?:[rR]adius|[cC]orner)\s*=(?!=)/g,
    ],
    type: [/\.system\(\s*size\s*:/g, /\bofSize\s*:/g, /\.custom\([^()]*\bsize\s*:/g],
    color: [
      /\bColor\((?=\s*(?:red|white|hue|hex|light|cgColor|uiColor)\s*:|\s*(?:\.sRGB|\.displayP3)|\s*0x)/g,
      /\bUIColor\((?=\s*(?:red|white|hue|hex)\s*:)/g,
      /\b(?:Color|UIColor)\.(?:black|white|gray|red|green|blue|orange|yellow|pink|purple|brown|cyan|mint|teal|indigo|primary|secondary|accentColor|system\w+)\b/g,
      /(?<=[(:?,]\s*)\.(?:black|white|gray|red|green|blue|orange|yellow|pink|purple|brown|cyan|mint|teal|indigo)\b/g,
    ],
    tint: [/\bPalette\.\w+\.opacity\(/g],
  },
  kotlin: {
    files: ['apps/android/app/src/main/**/*.kt', 'apps/android/design/src/main/**/*.kt'],
    tokens: 'apps/android/design/src/main/kotlin/com/codync/android/design/DesignValues.kt',
    token: /val (\w+) = ([\d.]+)\.dp/g,
    unit: '.dp',
    space: [
      /\.(?:padding|absolutePadding|spacedBy)\(/g,
      /\bPaddingValues\(/g,
      /\bSpacer\(\s*(?:modifier\s*=\s*)?(?:Glance)?Modifier\s*\.(?:width|height|size)\(/g,
      /\b\w*(?:[sS]pacing|[gG]ap|[pP]adding|[iI]nset|[mM]argin|[iI]ndent)\s*(?::\s*Dp\??\s*)?=(?!=)/g,
    ],
    radius: [
      /\b(?:Uneven)?RoundedRectangle\(/g,
      /\bRoundedCornerShape\(/g,
      /\.cornerRadius\(/g,
      /\b\w*(?:[rR]adius|[cC]orner)\s*(?::\s*Dp\??\s*)?=(?!=)/g,
    ],
    type: [/\bType\.system\(/g, /(?<!letterSpacing\s*=\s*)(?<![\w.(-])(?=\d+(?:\.\d+)?\.sp\b)/g],
    color: [
      /\bColor\((?=\s*(?:0x|red|\d))/g,
      /\bColor\.(?:Black|White|Gray|DarkGray|LightGray|Red|Green|Blue|Yellow|Cyan|Magenta)\b/g,
    ],
    tint: [/\bPalette\.\w+\.copy\(/g],
  },
}

/** Where a token gets its value, and what is drawn rather than laid out (visual-language.md#what-is-checked). */
const DEFINITIONS = /\/(?:Theme|DesignValues|AgentBrand|Palette|WidgetPalette|SystemLook|Type|CodyncTheme|AgentIcon)\.(?:swift|kt)$/
const DRAWN = /\/(?:ThinkingOrb\w*|CharacterAvatar|ProviderMascot|NotificationDotView|NotificationDots?|LeadAgentBadge|LevelDots|ProviderIcon\w*|UsageRing|ReasoningSlider|WidgetSetupDemo|DrawnSymbols|Symbols?|Glass|QrViewfinder|VoiceControls|CustomIcon(?:View)?)\.(?:swift|kt)$/

/** The reason on the finding's line or the line above that lets it stand. */
const EXCUSE = /\/\/.*design-value-ok: \S/

/** Numbers in a length that aren't one: the size a tile's corner comes from, and a count (`CGFloat(depth + 1) * indent`). */
const COUNTED = /\bRadius\.tile\([^()]*\)|\bCGFloat\([^()]*[a-z][^()]*\)/g
/** An opacity between none and all, wherever it stands in the argument (`pressed ? 0.14 : 0`). */
const FRACTION = /(?<![\w.])0?\.\d*[1-9]/

/** The numbers of an expression that are lengths, `[{ index, text, value, scaled }]`: not what is compared, counted or a share. */
function lengths(expression, unit) {
  const found = []
  for (const m of expression.matchAll(/(?<![\w.#$])(\d+(?:\.\d+)?|\.\d+)f?/g)) {
    const before = expression.slice(0, m.index).trimEnd()
    const after = expression.slice(m.index + m[0].length)
    // A Swift condition may include nested calls with counts, such as min(items.count, 4) > 1 ? …
    if (!unit && /^[^?:]*\?\s/.test(after)) continue
    const value = Number(m[1])
    if (unit ? !after.startsWith(unit) && !inUnit(expression, m.index, unit) : /^\w/.test(after)) continue
    if (value === 0 || /(?:==|!=|[<>]=?|%|\/|\.\.[.<]|\[)$/.test(before) || /^\s*(?:==|!=|[<>]=?|%|\.\.[.<]|\])/.test(after)) continue
    const scaled = /\*$/.test(before) || /^\s*\*/.test(unit && after.startsWith(unit) ? after.slice(unit.length) : after)
    if (scaled && value < 2) continue
    found.push({ index: m.index, text: m[0], value, scaled, bare: unit !== '' && !after.startsWith(unit) })
  }
  return found
}
/** Whether the number at `index` is in parentheses that carry the unit: `(depth * 16).dp`. */
function inUnit(expression, index, unit) {
  let depth = 0
  for (let i = index; i < expression.length; i++) {
    if (expression[i] === '(') depth++
    else if (expression[i] === ')' && --depth < 0) return expression.startsWith(unit, i + 1)
    else if (expression[i] === ',' && depth === 0) return false
  }
  return false
}

const SAID = {
  space: { off: "isn't a step of the spacing scale", all: (tokens) => tokens.map((t) => t.name).join(', ') },
  radius: { off: "isn't a corner of the design", all: (tokens) => tokens.map((t) => `${t.name} (${t.value})`).join(', ') },
}

/** The tokens of one kind, smallest first: `[{ name: 'Space.s8', value: 8 }]`. */
export function phoneTokens(text, { token }, group) {
  const block = text.slice(text.search(new RegExp(`\\b(?:enum|object) ${group} \\{`)))
  return [...block.slice(0, block.indexOf('\n}')).matchAll(token)].map(([, name, value]) => ({ name: `${group}.${name}`, value: Number(value) })).sort((a, b) => a.value - b.value)
}

/** The design's text styles with their size at the default text size (visual-language.md#type): the platform's, `display` and `mini`. */
const STYLES = { mini: 10, caption2: 11, caption: 12, footnote: 13, subheadline: 15, callout: 16, body: 17, title3: 20, title2: 22, title: 28, largeTitle: 34, display: 48 }
/** The style nearest to a text of `size`. */
const styleOf = (size) => Object.entries(STYLES).reduce((best, style) => (Math.abs(style[1] - size) < Math.abs(best[1] - size) ? style : best))[0]

/** What is wrong in one source, `[{ line, message, index?, length?, fix? }]`: `fix` is the text to put at `index`. */
export function designValues(text, language, tokens) {
  const phone = PHONES[language]
  const source = code(text, language)
  const found = new Map()
  const lineOf = (index) => source.slice(0, index).split('\n').length
  const add = (index, finding) => found.has(index) || found.set(index, { line: lineOf(index), index, ...finding })
  const each = (patterns, take) => {
    for (const pattern of patterns) {
      for (const m of source.matchAll(pattern)) {
        const from = m.index + m[0].length
        take(m, from, source.slice(from, source[from - 1] === '(' ? closing(source, from - 1) : argumentEnd(source, from)))
      }
    }
  }
  for (const kind of ['space', 'radius']) {
    each(phone[kind], (_, from, expression) => {
      for (const { index, text: number, value, bare } of lengths(expression.replace(COUNTED, (part) => ' '.repeat(part.length)), phone.unit)) {
        const same = tokens[kind].find((t) => t.value === value)
        const near = [tokens[kind].findLast((t) => t.value < value), tokens[kind].find((t) => t.value > value)].filter(Boolean)
        add(from + index, same
          ? { message: `${number}${phone.unit} is ${same.name}: write the token.`, ...(!bare && { length: number.length + phone.unit.length, fix: same.name }) }
          : { message: `${number}${phone.unit} ${SAID[kind].off}: use ${near.map((t) => `${t.name} (${t.value})`).join(' or ')}.` })
      }
    })
  }
  each(phone.type, (m, from, expression) => {
    const size = /^\s*(\d+(?:\.\d+)?)/.exec(expression) ?? (language === 'swift' && /[?:]\s*(\d+(?:\.\d+)?)/.exec(expression))
    if (size && !(language === 'swift' && onIcon(source, m.index))) add(m.index, { message: `a text of ${size[1]} is a size of its own: use the text style ${language === 'swift' ? '.' : 'Type.'}${styleOf(Number(size[1]))}.` })
  })
  if (language === 'kotlin') each([/\bColor\(/g], (m, _, expression) => {
    if (/\b0x[\da-f]+/i.test(expression)) add(m.index, { message: 'Color(…) is a color of its own: use a token of Palette with light and dark values.' })
  })
  each(phone.color, (m) => add(m.index, { message: `${m[0].trim()}${m[0].endsWith('(') ? '…)' : ''} is a color of its own: use a token of Palette, which has a light and a dark value (Palette.white / Palette.black for what must not follow the theme).` }))
  each(phone.tint, (m, _, expression) => {
    if (FRACTION.test(expression)) add(m.index, { message: `${m[0]}…) is a tint of its own: a fill is Palette.field (a well, a row), or Palette.fieldStrong (pressed, chosen).` })
  })
  const lines = text.split('\n')
  return [...found.values()].filter(({ line }) => !EXCUSE.test(lines[line - 1]) && !EXCUSE.test(lines[line - 2] ?? '')).sort((a, b) => a.index - b.index)
}

/** Whether the modifier at `index` is on a symbol (`Image(systemName:)`), whose size is an icon's and not a text's. */
function onIcon(source, index) {
  // Back over the chain of modifiers this one is in, to the view it began with.
  let i = source.lastIndexOf('.font', index)
  if (i < 0 || index - i > 40) return false
  for (;;) {
    let j = i - 1
    while (/\s/.test(source[j] ?? '')) j--
    if (source[j] === ')' || source[j] === '}') {
      let depth = 0
      for (; j >= 0; j--) {
        if (')}]'.includes(source[j])) depth++
        else if ('({['.includes(source[j]) && --depth === 0) break
      }
      j--
      while (/\s/.test(source[j] ?? '')) j--
    }
    const end = j + 1
    while (/\w/.test(source[j] ?? '')) j--
    const name = source.slice(j + 1, end)
    if (source[j] === '.') {
      i = j
      continue
    }
    return /(?:[iI]mage|[iI]con|[sS]ymbol|[gG]lyph)$/.test(name)
  }
}

/** Every finding in what `src` (repo-lint's reader) checks, `{ file, text, tokens, findings }`. */
function* read(src) {
  for (const [language, phone] of Object.entries(PHONES)) {
    const files = src.list(phone.files).filter((file) => !DEFINITIONS.test(file) && !DRAWN.test(file))
    if (!files.length) continue
    const named = src.read(phone.tokens)
    const tokens = { space: phoneTokens(named, phone, 'Space'), radius: phoneTokens(named, phone, 'Radius') }
    for (const file of files) {
      const text = src.read(file)
      yield { file, language, text, findings: designValues(text, language, tokens) }
    }
  }
}

/** repo-lint's check: the findings as `file:line: what to write`. */
export const phoneDesignValues = (src) => [...read(src)].flatMap(({ file, findings }) => findings.map(({ line, message }) => `${file}:${line}: ${message}`))

const IMPORTS = { swift: 'import CodyncKit', kotlin: 'import com.codync.android.design.' }
/** The text with every finding that has a fix fixed, and the tokens imported. */
export function fixed(text, language, findings, file) {
  const fixes = findings.filter((f) => f.fix)
  let out = text
  for (const { index, length, fix } of fixes.toReversed()) out = out.slice(0, index) + fix + out.slice(index + length)
  if (language === 'swift') return fixes.length && !file.includes('/CodyncKit/') && !out.includes(IMPORTS.swift) ? out.replace(/^import /m, `${IMPORTS.swift}\nimport `) : out
  if (/^package com\.codync\.android\.design$/m.test(out)) return out
  for (const group of ['Space', 'Radius']) {
    const line = `${IMPORTS.kotlin}${group}`
    if (!fixes.some((f) => f.fix.startsWith(`${group}.`)) || new RegExp(`^${line}$|^${IMPORTS.kotlin}\\*$`, 'm').test(out)) continue
    const imports = [...out.matchAll(/^import .*$/gm)]
    const next = imports.find((m) => m[0] > line)
    out = next ? out.slice(0, next.index) + `${line}\n` + out.slice(next.index) : out.replace(imports.at(-1)[0], `${imports.at(-1)[0]}\n${line}`)
  }
  return /\.dp\b/.test(out.replace(/^import .*$/gm, '')) ? out : out.replace(/^import androidx\.compose\.ui\.unit\.dp\n/m, '')
}

function main() {
  const root = join(import.meta.dirname, '..')
  const git = (...args) => execFileSync('git', ['-C', root, ...args], { encoding: 'utf8', maxBuffer: 1 << 26 })
  const src = {
    list: (globs) => git('ls-files', '--cached', '--others', '--exclude-standard', '--', ...globs.map((glob) => `:(glob)${glob}`)).split('\n').filter(Boolean),
    read: (file) => readFileSync(join(root, file), 'utf8'),
  }
  let left = 0
  for (const { file, language, text, findings } of read(src)) {
    const fixes = process.argv.includes('--fix') ? findings.filter((f) => f.fix) : []
    if (fixes.length) writeFileSync(join(root, file), fixed(text, language, findings, file))
    for (const finding of findings.filter((f) => !fixes.includes(f))) {
      left++
      console.error(`${file}:${finding.line}: ${finding.message}`)
    }
  }
  if (left) process.exitCode = 1
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) main()
