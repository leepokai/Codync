// The phones' colors: node tools/phone-palette-test.mjs. The iPhone's and Android's `Palette` hold the same light and
// dark values, the website's live phone their light ones, and the ground, ink and bubbles are the ones the visual
// language names (docs/design/visual-language.md#color). Changing one of those is a design decision: change it here too.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'

const read = (path) => readFileSync(join(import.meta.dirname, '..', path), 'utf8')

/** Each token's [light, dark] in a Palette source: `pattern` captures its name, light and dark. */
const tokens = (source, pattern) => Object.fromEntries([...source.matchAll(pattern)].map(([, name, light, dark]) => [name, [light, dark]]))

const swift = read('apps/ios/Kit/Sources/CodyncKit/Design/Theme.swift')
const ios = tokens(swift.slice(swift.indexOf('enum Palette {'), swift.indexOf('enum AvatarPalette')), /static let (\w+) = Color\(light: 0x(\w{6}), dark: 0x(\w{6})\)/g)
const android = tokens(read('apps/android/design/src/main/kotlin/com/codync/android/design/Palette.kt'), /val (\w+): Color .*? pair\(0x(\w{6}), 0x(\w{6})\)/g)
const web = Object.fromEntries([...read('web/app/components/live-phone/data.ts').matchAll(/^ {2}(\w+): "#(\w{6})",$/gm)].map(([, name, hex]) => [name, hex]))

const pinned = {
  background: ['FFFFFF', '0A0A0A'],
  surface: ['F4F4F4', '141414'],
  bubbleAgent: ['F0F0F0', '1C1C1C'],
  bubbleUser: ['E2E2E2', '363636'],
  text: ['141414', 'F2F2F2'],
  secondary: ['6B6B6B', '9A9A9A'],
  codeBackground: ['F4F4F4', '111111'],
}

for (const [name, pair] of Object.entries(pinned)) {
  assert.deepEqual(ios[name], pair, `iPhone ${name}`)
  assert.deepEqual(android[name], pair, `Android ${name}`)
  assert.equal(web[name], pair[0], `website ${name}`)
}
// The tokens both phones have, whichever way each side writes the rest.
for (const name of Object.keys(ios)) if (android[name]) assert.deepEqual(android[name], ios[name], `Android ${name} differs from the iPhone's`)

console.log('phone palette: ok')
