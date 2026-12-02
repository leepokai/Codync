// The stylesheet half of the loading rule in eslint.config.mjs (ESLint here reads no CSS): loading and working marks
// are the app's own thinking orb (docs/design/visual-language.md), so no stylesheet turns something forever (a
// hand-made spinner) or pulses a dot or mark forever (a hand-made working mark).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readdirSync, readFileSync } from 'node:fs'
import { join, relative } from 'node:path'

const renderer = join(import.meta.dirname, '../src/renderer')
const FIX = "use Spinner (components/Controls.tsx) for loading and WorkDot or ThinkingOrb for a working or needs-you mark"

const stylesheets = (dir) => readdirSync(dir, { withFileTypes: true, recursive: true })
  .filter((e) => e.isFile() && e.name.endsWith('.css'))
  .map((e) => join(e.parentPath, e.name))

/** Every `@keyframes name { … }` body by name. */
function keyframes(css) {
  const found = new Map()
  for (const m of css.matchAll(/@keyframes\s+([\w-]+)\s*\{((?:[^{}]*\{[^{}]*\})*[^{}]*)\}/g)) found.set(m[1], m[2])
  return found
}

/** Each rule's selector with the animations it runs forever (`infinite`). */
function endless(css) {
  const rules = []
  for (const m of css.matchAll(/([^{}@]+)\{([^{}]*)\}/g)) {
    const names = [...m[2].matchAll(/animation(?:-name)?\s*:\s*([^;]+)/g)]
      .filter((a) => /\binfinite\b/.test(a[1]) || /animation-iteration-count\s*:\s*infinite/.test(m[2]))
      .flatMap((a) => a[1].split(',').map((part) => part.trim().split(/\s+/).find((w) => /^[a-z][\w-]*$/i.test(w) && !/^(infinite|linear|ease|ease-in|ease-out|ease-in-out|alternate|both|forwards|backwards|none)$/.test(w))))
      .filter(Boolean)
    if (names.length) rules.push({ selector: m[1].trim(), names })
  }
  return rules
}

test('no stylesheet builds its own spinner or pulsing working dot', () => {
  const found = []
  const sheets = stylesheets(renderer).map((file) => ({ file, css: readFileSync(file, 'utf8') }))
  const frames = new Map(sheets.flatMap(({ css }) => [...keyframes(css)]))
  for (const { file, css } of sheets) {
    for (const { selector, names } of endless(css)) {
      for (const name of names) {
        const body = frames.get(name) ?? ''
        if (/rotate\(/.test(body)) found.push(`${relative(renderer, file)}: "${selector}" turns forever (@keyframes ${name})`)
        else if (/(^|[\s.#-])(dot|mark)\b/.test(selector)) found.push(`${relative(renderer, file)}: "${selector}" pulses a dot forever (@keyframes ${name})`)
      }
    }
  }
  assert.deepEqual(found, [], `A hand-made loading or working indicator: ${FIX}.\n${found.join('\n')}`)
})
