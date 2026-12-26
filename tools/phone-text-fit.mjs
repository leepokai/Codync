// A text stays inside its box on the phones (docs/design/visual-language/text-that-fits.md): whatever a view writes to
// keep a text on its line, or as wide as its words, lies over its neighbours sooner or later. Read from the text, without
// a build, as the design's values are (phone-design-values.mjs). What a source can't tell, how wide a text gets on its
// screen, is measured on the screens themselves (tools/ui-screenshots/text-fit.mjs).
import { PHONES } from './phone-design-values.mjs'
import { closing, code, unexcused } from './source-text.mjs'

/** What follows an expression that ends at `from`, in order: `{ name, args }` of each `.name(…) { … }`. */
function* modifiers(source, from) {
  for (let at = from; ; ) {
    const name = /\s*\.(\w+)/y
    name.lastIndex = at
    const next = name.exec(source)
    if (!next) return
    const start = name.lastIndex
    for (at = start; ; ) {
      const closure = /\s*\{/y
      closure.lastIndex = at
      if (source[at] !== '(' && !closure.test(source)) break
      at = closing(source, source[at] === '(' ? at : closure.lastIndex - 1) + 1
    }
    yield { name: next[1], args: source.slice(start, at) }
  }
}

/** A symbol's size that no text size changes. */
const FIXED = { fixedTextSize: /^/, dynamicTypeSize: /^/, resizable: /^/, font: /\bsize:|\.(?:mini|display)\b/ }

const SYMBOL = /\bImage\(systemName:/g

/** The symbols in the size of a text, which grows, in a slot whose size doesn't: `.frame(width: 32)`. */
function* growingSymbols(source) {
  for (const { index } of source.matchAll(SYMBOL)) {
    for (const { name, args } of modifiers(source, closing(source, source.indexOf('(', index)) + 1)) {
      if (FIXED[name]?.test(args)) break
      if (name !== 'frame' || !/\b(?:width|height):/.test(args)) continue
      yield index
      break
    }
  }
}

/** What keeps a text from giving way, and what to write instead: `[pattern, message]`, or what finds the places in its stead. */
const RULES = {
  swift: [
    [
      /\.fixedSize\((?:\)|\s*horizontal:(?!\s*false\b))/g,
      'fixedSize keeps a text as wide as its words, over what stands beside it: let it wrap, put what stands after words in `WordsRow`, or give what keeps its room `.layoutPriority(1)`.',
    ],
    [
      growingSymbols,
      "A symbol in a text's size grows with the reader's text, out of a slot that doesn't and over what stands beside it: `.fixedTextSize()` before the `.frame`.",
    ],
  ],
  kotlin: [
    [
      /^import androidx\.compose\.(?:material3\.(?:Text\b|\*)|foundation\.text\.BasicText\b)|\bmaterial3\.Text(?=\()/gm,
      "Material's text stops in the middle of a letter where it has no room: import `com.codync.android.design.Text`, which ends in \"…\".",
    ],
    [/\bTextOverflow\.(?:Clip|Visible)\b/g, 'A text cut in the middle of a letter, or written past its box: leave `overflow` out, and it ends in "…" where its lines run out.'],
    [/\bsoftWrap\s*=\s*false\b/g, 'A text that may not wrap sticks out of its box once its words are longer: `maxLines = 1` ends it in "…", or let it wrap.'],
    [/\bwrapContent(?:Width|Size)\([^()]*\bunbounded\s*=\s*true/g, 'What takes no notice of its width lies over what stands beside it: let the text wrap, or end in "…" with `maxLines = 1`.'],
  ],
}

/** Where our own text is made of Material's. */
const DEFINITION = 'apps/android/design/src/main/kotlin/com/codync/android/design/Text.kt'

const places = (source, find) => [...(typeof find === 'function' ? find(source) : Array.from(source.matchAll(find), (m) => m.index))]

/** What keeps a text from giving way in one source, `[{ line, message }]`. */
export function textFit(text, language) {
  // Only what is written at all is worth reading as code. A symbol's modifiers are followed there alone: a comment among them ends them here.
  if (!RULES[language].some(([find]) => places(text, typeof find === 'function' ? SYMBOL : find).length)) return []
  const source = code(text, language)
  const found = RULES[language].flatMap(([find, message]) =>
    places(source, find).map((index) => ({ line: source.slice(0, index).split('\n').length, message })))
  return unexcused(found, text, 'text-fit').sort((a, b) => a.line - b.line)
}

/** repo-lint's check: the findings as `file:line: what to write`. */
export const phoneTextFit = (src) => Object.entries(PHONES).flatMap(([language, { files }]) =>
  src.list(files).filter((file) => file !== DEFINITION).flatMap((file) => textFit(src.read(file), language).map(({ line, message }) => `${file}:${line}: ${message}`)))
