// The stylesheet half of the loading rule in eslint.config.mjs (ESLint here reads no CSS): loading and working marks
// are the app's own thinking orb (docs/design/visual-language.md), so no stylesheet turns something forever (a
// hand-made spinner) or pulses a dot or mark forever (a hand-made working mark). Read with regexes: an animation set
// through a custom property (`animation: var(--x)`) or inside nested CSS is not followed (the renderer has neither).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readdirSync, readFileSync } from 'node:fs'
import { join, relative } from 'node:path'

const renderer = join(import.meta.dirname, '../src/renderer')
const FIX = 'use Spinner (components/Controls.tsx) for loading and WorkDot or ThinkingOrb for a working or needs-you mark'

const stylesheets = (dir) => readdirSync(dir, { withFileTypes: true, recursive: true })
  .filter((e) => e.isFile() && e.name.endsWith('.css'))
  .map((e) => join(e.parentPath, e.name))

/** Every `@keyframes name { … }` body by name. */
function keyframes(css) {
  const found = new Map()
  for (const m of css.matchAll(/@keyframes\s+([\w-]+)\s*\{((?:[^{}]*\{[^{}]*\})*[^{}]*)\}/g)) found.set(m[1], m[2])
  return found
}

/** The `@keyframes` names an `animation` or `animation-name` value runs: the words that name known keyframes. */
const animationNames = (value, frames) => value.split(/[\s,]+/).filter((w) => frames.has(w))

/** Each rule's selector with the animations it runs forever (`infinite`). */
function endless(css, frames) {
  const rules = []
  for (const m of css.matchAll(/([^{}@]+)\{([^{}]*)\}/g)) {
    const countInfinite = /animation-iteration-count\s*:\s*infinite/.test(m[2])
    const names = [...m[2].matchAll(/animation(?:-name)?\s*:\s*([^;]+)/g)]
      .filter((a) => countInfinite || /\binfinite\b/.test(a[1]))
      .flatMap((a) => animationNames(a[1], frames))
    if (names.length) rules.push({ selector: m[1].trim(), names })
  }
  return rules
}

const turns = /\brotate(?:[XYZ]|3d)?\s*\(|(?:^|[;{\s])rotate\s*:/
const dotOrMark = /(^|[\s.#-])(dots?|marks?)\b/

/** Every hand-made spinner or pulsing dot in the given stylesheets, one line each. */
function handMadeIndicators(sheets) {
  const frames = new Map(sheets.flatMap(({ css }) => [...keyframes(css)]))
  const found = []
  for (const { file, css } of sheets) {
    for (const { selector, names } of endless(css, frames)) {
      for (const name of names) {
        if (turns.test(frames.get(name))) found.push(`${file}: "${selector}" turns forever (@keyframes ${name})`)
        else if (dotOrMark.test(selector)) found.push(`${file}: "${selector}" pulses a dot forever (@keyframes ${name})`)
      }
    }
  }
  return found
}

test('no stylesheet builds its own spinner or pulsing working dot', () => {
  const sheets = stylesheets(renderer).map((file) => ({ file: relative(renderer, file), css: readFileSync(file, 'utf8') }))
  const found = handMadeIndicators(sheets)
  assert.deepEqual(found, [], `A hand-made loading or working indicator: ${FIX}.\n${found.join('\n')}`)
})

test('the check finds each way of writing a spinner or pulsing dot', () => {
  const css = `
    @keyframes turn { to { transform: rotate(360deg) } }
    @keyframes turnZ { to { transform: rotateZ(360deg) } }
    @keyframes turnProp { to { rotate: 360deg } }
    @keyframes fade { 50% { opacity: 0.3 } }
    .a { animation: turn 1s linear infinite }
    .b { animation: 1s linear infinite reverse turnZ }
    .c { animation: 1s linear 0s infinite running turnProp }
    .d { animation-name: turn; animation-iteration-count: infinite }
    .work-dots span { animation: fade 1s infinite alternate }
    .fine { animation: fade 1s infinite }
    .once { animation: turn 1s }
  `
  assert.deepEqual(handMadeIndicators([{ file: 'probe.css', css }]).map((line) => line.split('"')[1]), ['.a', '.b', '.c', '.d', '.work-dots span'])
})
