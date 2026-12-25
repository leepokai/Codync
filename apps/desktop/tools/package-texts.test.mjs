import assert from 'node:assert/strict'
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs'
import { createRequire } from 'node:module'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { fileURLToPath } from 'node:url'
import { installerTexts, writeReasons } from './package-texts.cjs'

const require = createRequire(import.meta.url)
const { getConfig } = require('app-builder-lib/out/util/config/config')
const { bundledLanguages, lcid } = require('app-builder-lib/out/util/langs')
const project = fileURLToPath(new URL('..', import.meta.url))
const catalog = (language) => JSON.parse(readFileSync(join(project, `../ios/Kit/Sources/CodyncKit/Resources/Languages/${language}.json`), 'utf8'))
const [traditional, simplified, german, portuguese] = ['zh-Hant', 'zh-Hans', 'de', 'pt-BR'].map(catalog)
const config = await getConfig(project, null, null)

/** The language folders of a made-up app, with what is written in them. */
function reasons(folders, extendInfo) {
  const resources = mkdtempSync(join(tmpdir(), 'codync-lproj-'))
  try {
    for (const folder of folders) mkdirSync(join(resources, `${folder}.lproj`))
    writeReasons(resources, extendInfo)
    return Object.fromEntries(folders.map((folder) => [folder, readdirSync(join(resources, `${folder}.lproj`)).map((file) => `${file}\n${readFileSync(join(resources, `${folder}.lproj`, file), 'utf8')}`).join('')]))
  } finally {
    rmSync(resources, { recursive: true, force: true })
  }
}

test("macOS says why it asks for a permission in the computer's language", () => {
  const { extendInfo } = config.mac
  const folders = ['de', 'en', 'es', 'es_419', 'fr', 'it', 'ja', 'ko', 'nl', 'pt_PT', 'ru', 'zh_CN', 'zh_TW']
  const written = reasons(folders, { ...extendInfo, LSUIElement: true })
  const expected = (phrases) => `InfoPlist.strings\n${Object.entries(extendInfo).map(([name, reason]) => `${name} = ${JSON.stringify(phrases[reason])};\n`).join('')}`
  assert.equal(written.zh_TW, expected(traditional))
  assert.equal(written.zh_CN, expected(simplified))
  assert.equal(written.pt_PT, expected(portuguese))
  assert.equal(written.es_419, written.es)
  assert.match(written.de, /^NSMicrophoneUsageDescription = "Diktiere /m)
  // Info.plist's own English is what they fall back to.
  assert.equal(written.en + written.nl, '')
  assert.throws(() => reasons(folders, { NSCameraUsageDescription: 'Nothing here.' }), /"Nothing here\." is in no catalog/)
  assert.throws(() => reasons(folders.filter((folder) => folder !== 'ko'), extendInfo), /no language folder for ko/)
})

test('the Windows installer says everything in each of its languages', () => {
  const script = readFileSync(join(project, 'resources/installer.nsh'), 'utf8')
  const names = [...script.matchAll(/^LangString (\w+) 1033 /gm)].map(([, name]) => name)
  const texts = new Map(installerTexts(script).trimEnd().split('\n').map((line) => /^LangString (\w+ \d+) "(.+)"$/.exec(line).slice(1)))
  assert.deepEqual([...texts.keys()].sort(), bundledLanguages.filter((tag) => tag !== 'en_US').flatMap((tag) => names.map((name) => `${name} ${lcid[tag]}`)).sort())
  assert.equal(texts.get(`codyncPrivacyPolicy ${lcid.zh_TW}`), traditional['Privacy Policy'])
  assert.equal(texts.get(`codyncPrivacyPolicy ${lcid.pt_PT}`), portuguese['Privacy Policy'])
  assert.equal(texts.get(`codyncPrivacyPolicy ${lcid.nl_NL}`), 'Privacy Policy')
  assert.throws(() => installerTexts('LangString codyncOther 1033 "Nothing here."'), /"Nothing here\." is in no catalog/)
})

test('a Linux launcher shows the line under the name in every language', () => {
  const { entry } = config.linux.desktop
  assert.equal(entry.StartupWMClass, 'Codync')
  const phrase = 'Your coding agents, as teammates.'
  assert.deepEqual(
    [entry['Comment[zh_TW]'], entry['Comment[zh_HK]'], entry['Comment[zh]'], entry['Comment[de]'], entry['Comment[pt]']],
    [traditional, traditional, simplified, german, portuguese].map((phrases) => phrases[phrase]),
  )
})
