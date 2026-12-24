// Text that stays English in every language, for `tools/repo-lint.mjs` (docs/guides/localization.md#what-is-checked): one
// that reaches the screen, a notification or a screen reader without the translator, and one given to the translator that
// no catalog has. `text-flow.mjs` follows the values, so it is found where it is written: in a `when`, a constant, a
// model's property, or a file far from the view that shows it.
import { PHONES } from './phone-design-values.mjs'
import { CATALOG, Phrases, quoted, worded } from './phrases.mjs'
import { enclosing, unlabelled } from './source-names.mjs'
import { TextFlow } from './text-flow.mjs'

/**
 * How each app says things. `translators` look their argument up in the catalogs, `speaks` build a sentence of their own in
 * the app's language, `fills` put values into a template. `shows` are the
 * calls that put a text in front of someone, with the arguments that hold it, by place or by name; `Action.Builder` is the
 * `Builder` of `Action` only. `labels` are arguments and `sets` properties that hold one whatever they belong to.
 */
const CLIENTS = [
  {
    language: 'kotlin',
    files: [...PHONES.kotlin.files, 'apps/android/core/src/main/**/*.kt'],
    translators: new Set(['tr', 'translate', 'translated']),
    speaks: new Set(['spokenReset']),
    fills: new Set(['fill']),
    shows: {
      ...{ Text: [0, 'text'], BasicText: [0, 'text'], onClick: [0, 'label'], onLongClick: [0, 'label'], CustomAccessibilityAction: [0, 'label'] },
      // Notifications, shortcuts, toasts and the share sheet.
      ...{ setContentTitle: [0], setContentText: [0], setSubText: [0], setTicker: [0], setBigContentTitle: [0], bigText: [0], setSummaryText: [0] },
      ...{ setShortCriticalText: [0], setName: [0] },
      ...{ addAction: [1], 'Action.Builder': [1], NotificationChannel: [1], setShortLabel: [0], setLongLabel: [0], makeText: [1], createChooser: [1] },
    },
    labels: ['contentDescription', 'onClickLabel', 'onLongClickLabel', 'onDoubleClickLabel', 'stateDescription'],
    sets: ['contentDescription', 'stateDescription', 'paneTitle', 'subtitle', 'label'],
  },
  {
    language: 'swift',
    files: [...PHONES.swift.files, 'apps/ios/NotificationService/**/*.swift'],
    translators: new Set(['tr', 'translate']),
    speaks: new Set(['resetLine']),
    fills: new Set(['L10n.fill']),
    shows: {
      ...{ Text: [0, 'verbatim'], Label: [0], LabeledContent: [0, 'value'], Button: [0], Toggle: [0], Picker: [0], Menu: [0], Link: [0], ShareLink: [0] },
      ...{ TextField: [0], SecureField: [0], searchable: ['prompt'], Section: [0], DisclosureGroup: [0], Stepper: [0], DatePicker: [0], Tab: [0] },
      ...{ ProgressView: [0], ContentUnavailableView: [0], navigationTitle: [0], alert: [0], confirmationDialog: [0], help: [0] },
      ...{ accessibilityLabel: [0], accessibilityHint: [0], accessibilityValue: [0], accessibilityAction: ['named'], accessibilityCustomContent: [0, 1] },
      ...{ UIAccessibilityCustomAction: ['name'], Announcement: [0], UNNotificationAction: ['title'], configurationDisplayName: [0], displayName: [0], description: [0] },
      ...{ UIAction: ['title'], UIMenu: ['title'], UIKeyCommand: ['title'], UIBarButtonItem: ['title'], UIAlertAction: ['title'], UIAlertController: ['title', 'message'] },
    },
    labels: [],
    sets: [
      ...['accessibilityLabel', 'accessibilityHint', 'accessibilityValue', 'title', 'subtitle', 'body', 'placeholder', 'text', 'prompt'],
      ...['localizedReason', 'localizedCancelTitle', 'localizedFallbackTitle'],
    ],
  },
]

/**
 * What Android reads from the package by itself: a `<string>`, which the build translates (`TranslatedStrings` in
 * `apps/android/app/build.gradle.kts`), and an attribute that shows a text, which should name one.
 */
const PACKAGE = {
  files: ['apps/android/app/src/main/AndroidManifest.xml', 'apps/android/app/src/main/res/**/*.xml'],
  text: /<string name="\w+">([^<]*)<|\sandroid:(?:label|text|title|hint|description|contentDescription)="([^"@?][^"]*)"/g,
}

/** Xcode's own previews of the widgets, with made-up data. */
const PREVIEWS = 'apps/ios/Widgets/WidgetPreviews.swift'

/** The reason that lets a text stay as it is: on its line or that of the place that shows it, or by itself on the one above. */
const EXCUSE = /\/\/.*interface-text-ok: \S/

/** repo-lint's check: `file:line: what is wrong` for each text, in the apps the change touches. */
export function interfaceText(src) {
  if (!src.exists(CATALOG)) return []
  const phrases = new Phrases(src.read(CATALOG))
  return [...CLIENTS.flatMap((client) => inSources(src, client, phrases)), ...inPackage(src, phrases)]
}

function inSources(src, client, phrases) {
  if (!src.list([...client.files, CATALOG]).length) return []
  const flow = new TextFlow(src.readAll(src.tree(client.files).filter((file) => file !== PREVIEWS)), client)
  const found = new Map()
  const add = (node, words, said) => {
    if (!found.has(node) && worded(words) && !excused(node)) found.set(node, { file: node.source.file, line: node.source.line(node.start), said })
  }
  const missing = (texts) => texts.flatMap((one) => phrases.missing(one)).forEach(({ node, said }) => add(node, said, `${quoted(said)} is in no catalog`))
  for (const { by, call, texts } of shown(flow, client)) {
    if (!texts.length || excused(call)) continue
    const place = `${by}, ${call.source.file.split('/').at(-1)}:${call.source.line(call.start)}`
    for (const { node, words, unwritten } of texts) add(node.source ? node : call, unwritten ?? words, `${unwritten ?? quoted(words)} is shown untranslated (${place})`)
  }
  for (const texts of translated(flow, client)) missing(texts.filter(({ unwritten }) => !unwritten))
  missing(flow.sentences().filter(({ words, part }) => !part || !phrases.within(words)))
  const lines = [...found.values()].sort((a, b) => a.file.localeCompare(b.file) || a.line - b.line).map(({ file, line, said }) => `${file}:${line}: ${said}`)
  return [...new Set(lines)]
}

function inPackage(src, phrases) {
  if (!src.list([...PACKAGE.files, CATALOG]).length) return []
  return src.readAll(src.tree(PACKAGE.files)).flatMap(({ file, text }) => [...text.matchAll(PACKAGE.text)].flatMap(({ index, 1: phrase, 2: literal }) => {
    const words = (phrase ?? literal).replaceAll('&amp;', '&').replaceAll("\\'", "'")
    if (!worded(words) || (phrase && phrases.written(words))) return []
    return [`${file}:${text.slice(0, index).split('\n').length}: ${quoted(words)} is ${phrase ? 'in no catalog' : 'shown untranslated (make it a <string> of res/values/strings.xml)'}`]
  }))
}

/** Whether a reason stands beside a text, or beside the place that shows it. */
function excused({ source, start }) {
  const lines = source.text.split('\n')
  const at = source.line(start) - 1
  return EXCUSE.test(lines[at]) || (/^\s*\/\//.test(lines[at - 1]) && EXCUSE.test(lines[at - 1]))
}

/** Each place that shows a text, with the untranslated strings it can show. */
function* shown(flow, { language, shows, labels, sets }) {
  for (const [name, calls] of flow.calls) {
    const known = Object.hasOwn(shows, name)
    for (const call of calls) {
      const owned = `${call.on?.at(-1)?.text}.${name}`
      const slots = [...(Object.hasOwn(shows, owned) ? shows[owned] : known ? shows[name] : []), ...labels]
      // One of our own of that name is followed to where it shows what it is given.
      if (!slots.length || (known && flow.resolve(call).some(({ param }) => !param))) continue
      for (const tokens of args(call, slots, language)) yield { by: name, call: call.node, texts: flow.texts({ level: call.node }, tokens) }
    }
  }
  for (const name of sets) {
    for (const { on, source, level, at, value } of flow.assignments.get(name) ?? []) {
      // In Swift, a view's own `title = …` or `self.title = …` is a value it keeps, not one it shows.
      if (language === 'swift' && (!on || on[0].text === 'self')) continue
      yield { by: `${name} =`, call: { source, start: at }, texts: flow.texts({ level }, value) }
    }
  }
}

/** The arguments of a call in `slots`: a number is one's place, a word its name. */
function args({ node }, slots, language) {
  let place = 0
  return node.source.split(node.tokens, true).flatMap((tokens) => {
    const value = unlabelled(node.source, tokens)
    const slot = value === tokens ? place : tokens[0].text
    if (value === tokens || language === 'kotlin') place++
    return slots.includes(slot) ? [value] : []
  })
}

/** What each call of a translator is given. One that builds its own sentence uses it for what it can't read. */
function* translated(flow, { translators, speaks }) {
  for (const name of translators) {
    for (const { node, level } of flow.calls.get(name) ?? []) {
      if (speaks.has(enclosing(level, 'function')?.name)) continue
      const [first] = node.source.split(node.tokens, true)
      if (first) yield flow.texts({ level: node }, first)
    }
  }
}
