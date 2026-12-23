// The phones' colors: node tools/phone-palette-test.mjs. The iPhone's and Android's `Palette` hold the same tokens with
// the same light and dark values, Android's widgets and the website's live phone take theirs from them, and the ground,
// ink and bubbles are the ones the visual language names (docs/design/visual-language.md#color). Changing one of those is
// a design decision: change it here too.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'

const read = (path) => readFileSync(join(import.meta.dirname, '..', path), 'utf8')

/**
 * Each token of a `Palette`, `{ name: value }`: `[light, dark]`, one color for both themes, or a tint as `text at 0.06`.
 * `patterns` captures a token's name and, for each of the three, its values as its platform writes them.
 */
const palette = (source, { pair, single, tint }) => Object.fromEntries([
  ...[...source.matchAll(pair)].map(([, name, light, dark]) => [name, [light, dark]]),
  ...[...source.matchAll(single)].map(([, name, hex]) => [name, hex]),
  ...[...source.matchAll(tint)].map(([, name, of, share]) => [name, `${of} at ${Number(share)}`]),
])

const ios = palette(read('apps/ios/Kit/Sources/CodyncKit/Design/Theme.swift'), {
  pair: /static let (\w+) = Color\(light: 0x(\w{6}), dark: 0x(\w{6})\)/g,
  single: /static let (\w+) = Color\(hex: 0x(\w{6})\)/g,
  tint: /static let (\w+) = (\w+)\.opacity\(([\d.]+)\)/g,
})
const android = palette(read('apps/android/design/src/main/kotlin/com/codync/android/design/Palette.kt'), {
  pair: /val (\w+): Color .*? pair\(0x(\w{6}), 0x(\w{6})\)/g,
  single: /val (\w+): Color get\(\) = hex\(0x(\w{6})\)/g,
  tint: /val (\w+): Color .*?get\(\) = (\w+)\.copy\(alpha = ([\d.]+)f\)/g,
})
const widgets = Object.fromEntries([...read('apps/android/app/src/main/kotlin/com/codync/android/WidgetPalette.kt')
  .matchAll(/val (\w+) = ColorProvider\(day = Color\(0xFF(\w{6})\), night = Color\(0xFF(\w{6})\)\)/g)].map(([, name, light, dark]) => [name, [light, dark]]))
const web = Object.fromEntries([...read('web/app/components/live-phone/data.ts').matchAll(/^ {2}(\w+): "#(\w{6})",$/gm)].map(([, name, hex]) => [name, hex]))

const pinned = {
  background: ['FFFFFF', '0A0A0A'],
  surface: ['F4F4F4', '141414'],
  bubbleAgent: ['F0F0F0', '1C1C1C'],
  bubbleUser: ['E2E2E2', '363636'],
  text: ['141414', 'F2F2F2'],
  secondary: ['6B6B6B', '9A9A9A'],
  tertiary: ['767676', '929292'],
  codeBackground: ['F4F4F4', '111111'],
}
for (const [name, pair] of Object.entries(pinned)) assert.deepEqual(ios[name], pair, `iPhone ${name}`)

// SwiftUI draws a shadow in a color; Android draws it from a height.
const { shadow, ...shared } = ios
assert.equal(shadow, 'black at 0.15')
assert.deepEqual(android, shared, "Android's Palette differs from the iPhone's")

// A widget's own ground is no token: the page's white, and in the dark the step above it.
const { ground, ...named } = widgets
assert.deepEqual(ground, [ios.background[0], ios.surface[1]], 'widget ground')
assert.ok(Object.keys(named).length, 'no widget colors read')
for (const [name, pair] of Object.entries(named)) assert.deepEqual(pair, ios[name], `widget ${name}`)

assert.ok(Object.keys(web).length, 'no website colors read')
for (const [name, hex] of Object.entries(web)) assert.equal(hex, Array.isArray(ios[name]) ? ios[name][0] : ios[name], `website ${name}`)

console.log('phone palette: ok')
