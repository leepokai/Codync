// What the system reads from our packages by itself, in every language the apps have: why macOS asks for a permission,
// what the Windows installer says, and the line a Linux launcher shows under the app's name. The English stands where it
// is used, its translations in the catalogs all apps share (docs/guides/localization.md).
const { readdirSync, readFileSync, writeFileSync } = require('node:fs')
const { basename, join } = require('node:path')
const { bundledLanguages, lcid } = require('app-builder-lib/out/util/langs')

const LANGUAGES = join(__dirname, '../../ios/Kit/Sources/CodyncKit/Resources/Languages')
const catalogs = Object.fromEntries(
  readdirSync(LANGUAGES).map((file) => [basename(file, '.json'), JSON.parse(readFileSync(join(LANGUAGES, file), 'utf8'))]),
)

/** The catalog a system's language takes, by the name Electron, NSIS and Linux give it: `de`, `pt_PT`, `zh_TW`. */
function catalogOf(tag) {
  const [language, region] = tag.split('_')
  if (language === 'zh') return ['TW', 'HK', 'MO'].includes(region) ? 'zh-Hant' : 'zh-Hans'
  return language === 'pt' ? 'pt-BR' : language
}

/** A phrase in a system's language, in English where no catalog has that language. */
function say(tag, phrase) {
  const catalog = catalogs[catalogOf(tag)]
  if (catalog && !catalog[phrase]) throw new Error(`"${phrase}" is in no catalog: add it (docs/guides/localization.md).`)
  return catalog?.[phrase] ?? phrase
}

/**
 * Writes the reasons of `extendInfo` into the language folders Electron's app comes with. The two halves of a universal app
 * are written before they are joined, so they must come out the same.
 */
function writeReasons(resources, extendInfo) {
  const reasons = Object.entries(extendInfo).filter(([name]) => name.endsWith('UsageDescription'))
  const tags = readdirSync(resources).filter((name) => name.endsWith('.lproj')).map((name) => basename(name, '.lproj'))
  const missing = Object.keys(catalogs).filter((name) => !tags.some((tag) => catalogOf(tag) === name))
  if (missing.length) throw new Error(`The Mac app has no language folder for ${missing.join(', ')} in ${resources}.`)
  for (const tag of tags.filter((name) => catalogs[catalogOf(name)])) {
    writeFileSync(join(resources, `${tag}.lproj/InfoPlist.strings`), reasons.map(([name, reason]) => `${name} = ${JSON.stringify(say(tag, reason))};\n`).join(''))
  }
}

/** The installer script's English strings (`LangString name 1033 "…"`) again for each other language it comes in, for NSIS refuses one without. */
function installerTexts(script) {
  const english = [...script.matchAll(/^LangString (\w+) 1033 "(.+)"$/gm)]
  const quoted = (text) => text.replaceAll('$', '$$$$').replaceAll('"', '$\\"')
  return bundledLanguages.filter((tag) => tag !== 'en_US').flatMap((tag) => english.map(([, name, text]) => `LangString ${name} ${lcid[tag]} "${quoted(say(tag, text))}"\n`)).join('')
}

/** The parent of electron-builder.yml: `Comment[de]`, `Comment[zh_TW]`… of the Linux launcher. A language without a region serves all of its regions. */
module.exports = () => {
  const tags = new Set([...Object.keys(catalogs).map((name) => name.split('-')[0]), 'zh_TW', 'zh_HK'])
  return { linux: { desktop: { entry: Object.fromEntries([...tags].map((tag) => [`Comment[${tag}]`, say(tag, 'Your coding agents, as teammates.')])) } } }
}
module.exports.installerTexts = installerTexts
module.exports.writeReasons = writeReasons
