import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'

const repo = new URL('../../../../../', import.meta.url)
const source = (path: string) => readFileSync(new URL(path, repo), 'utf8')
const strings = (text: string) => [...text.matchAll(/["']([a-z]+)["']/g)].map((match) => match[1])

test('avatar shape ids are unique and every platform offers the host catalog', () => {
  const desktop = source('apps/desktop/src/renderer/lib/theme.ts').match(/export const AVATAR_SHAPES = \[([\s\S]*?)\]/)?.[1]
  const host = source('host/src/store/model.rs').match(/pub const AVATAR_SHAPES:[^=]+= \[([\s\S]*?)\];/)?.[1]
  const ios = source('apps/ios/Kit/Sources/CodyncKit/Design/Theme.swift').match(/public static let shapes = \[([\s\S]*?)\]/)?.[1]
  const android = source('apps/android/design/src/main/kotlin/com/codync/android/design/CharacterAvatar.kt').match(/val shapes = listOf\(([\s\S]*?)\)/)?.[1]
  const androidDraft = source('apps/android/core/src/main/kotlin/com/codync/android/core/BotDraft.kt').match(/val AVATAR_SHAPES = listOf\(([\s\S]*?)\)/)?.[1]
  const catalogs = [desktop, host, ios, android, androidDraft]
  for (const catalog of catalogs) assert.ok(catalog, 'a shape catalog is missing')
  const shapes = strings(desktop!)
  assert.deepEqual(new Set(shapes).size, shapes.length)
  for (const catalog of catalogs) assert.deepEqual(strings(catalog!), shapes)
})

test('the original avatar shape ids keep their order at the front of the catalog', () => {
  const desktop = source('apps/desktop/src/renderer/lib/theme.ts').match(/export const AVATAR_SHAPES = \[([\s\S]*?)\]/)?.[1]
  assert.deepEqual(strings(desktop!).slice(0, 8), ['blob', 'pebble', 'squircle', 'tablet', 'wedge', 'hex', 'cloud', 'teardrop'])
})
