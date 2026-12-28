// Text that stays English in every language, for `tools/repo-lint.mjs` (docs/guides/localization.md#what-is-checked): one
// that reaches the screen, a notification or a screen reader without the translator, and one given to the translator that
// no catalog has. `text-flow.mjs` follows the values, so it is found where it is written: in a `when`, a constant, a
// model's property, or a file far from the view that shows it.
import { PHONES } from './phone-design-values.mjs'
import { CATALOG, Phrases, keyLine, quoted, worded } from './phrases.mjs'
import { enclosing, lastStep, unlabelled } from './source-names.mjs'
import { HOLE, itemsOf } from './source-tree.mjs'
import { TextFlow } from './text-flow.mjs'

/** How the iPhone's code and the Mac helper's says things, as `CLIENTS` tells. */
const SWIFT = {
  language: 'swift',
  translators: new Set(['tr', 'translate']),
  speaks: new Set(['resetLine']),
  fills: new Set(['L10n.fill']),
  shows: {
    Text: [0, 'verbatim'], Label: [0], LabeledContent: [0, 'value'], Button: [0], Toggle: [0], Picker: [0], Menu: [0], Link: [0], ShareLink: [0],
    TextField: [0], SecureField: [0], searchable: ['prompt'], Section: [0], DisclosureGroup: [0], Stepper: [0], DatePicker: [0], Tab: [0],
    ProgressView: [0], ContentUnavailableView: [0], navigationTitle: [0], alert: [0], confirmationDialog: [0], help: [0],
    accessibilityLabel: [0], accessibilityHint: [0], accessibilityValue: [0], accessibilityAction: ['named'], accessibilityCustomContent: [0, 1],
    UIAccessibilityCustomAction: ['name'], Announcement: [0], UNNotificationAction: ['title'], configurationDisplayName: [0], displayName: [0], description: [0],
    UIAction: ['title'], UIMenu: ['title'], UIKeyCommand: ['title'], UIBarButtonItem: ['title'], UIAlertAction: ['title'], UIAlertController: ['title', 'message'],
  },
  labels: [],
  sets: [
    'accessibilityLabel', 'accessibilityHint', 'accessibilityValue', 'title', 'subtitle', 'body', 'placeholder', 'text', 'prompt',
    'localizedReason', 'localizedCancelTitle', 'localizedFallbackTitle',
  ],
}

/**
 * How each app says things. `translators` look their argument up in the catalogs, those of `lines` each part of it
 * (`↵ open · esc close`), `speaks` build a sentence of their own in the app's language, `fills` put values into a template.
 * `shows` are the calls that put a text in front of someone, with the arguments that hold it, by place or by name;
 * `Action.Builder` is the `Builder` of `Action` only. `labels` are arguments and `sets` properties that hold one whatever
 * they belong to. `meant` tells which words are a phrase wherever they are written, `sentence`s where it is left out, and
 * `raises` the macros whose error is one when it starts with a capital letter.
 */
const CLIENTS = [
  {
    language: 'kotlin',
    files: [...PHONES.kotlin.files, 'apps/android/core/src/main/**/*.kt'],
    translators: new Set(['tr', 'translate', 'translated']),
    speaks: new Set(['spokenReset']),
    fills: new Set(['fill']),
    shows: {
      Text: [0, 'text'], BasicText: [0, 'text'], onClick: [0, 'label'], onLongClick: [0, 'label'], CustomAccessibilityAction: [0, 'label'],
      // Notifications, shortcuts, toasts and the share sheet.
      setContentTitle: [0], setContentText: [0], setSubText: [0], setTicker: [0], setBigContentTitle: [0], bigText: [0], setSummaryText: [0],
      setShortCriticalText: [0], setName: [0],
      addAction: [1], 'Action.Builder': [1], NotificationChannel: [1], setShortLabel: [0], setLongLabel: [0], makeText: [1], createChooser: [1],
    },
    labels: ['contentDescription', 'onClickLabel', 'onLongClickLabel', 'onDoubleClickLabel', 'stateDescription'],
    sets: ['contentDescription', 'stateDescription', 'paneTitle', 'subtitle', 'label'],
  },
  { ...SWIFT, files: [...PHONES.swift.files, 'apps/ios/NotificationService/**/*.swift'] },
  {
    // The Mac's screen helper: its badge, and what it answers whoever watches. The steps of a bot answer only the bot.
    ...SWIFT,
    files: ['apps/screen-macos/**/*.swift'],
    except: ['apps/screen-macos/AXTree.swift', 'apps/screen-macos/Driver.swift'],
  },
  {
    language: 'rust',
    files: ['host/src/tui/**/*.rs'],
    translators: new Set(['tr', 'translate_with', 'keys']),
    lines: new Set(['keys']),
    speaks: new Set(['reset_line']),
    // Every text of words is a phrase here, whether or not it ends a sentence.
    meant: (words) => / |^[A-Z][a-z]/.test(words.trim()),
    fills: new Set(['fill']),
    shows: {
      set_string: [2], set_stringn: [2], 'Span.raw': [0], 'Span.styled': [0], 'Span.from': [0],
      'Line.from': [0], 'Line.raw': [0], 'Line.styled': [0], 'Text.from': [0], 'Text.raw': [0], 'Text.styled': [0],
    },
    labels: [],
    sets: [],
  },
  {
    // What the computer says in a chat, on a card, in an alert or as an error: the apps look it up, so nothing translates it here.
    language: 'rust',
    files: ['host/src/**/*.rs', 'host/crates/*/src/**/*.rs', 'apps/screen-linux/src/**/*.rs'],
    except: [
      // The terminal, above.
      'host/src/tui/**',
      // What agents are told and answered: prompts, the tools they call and what those say.
      'host/src/prompt/**', 'host/src/**/prompts.rs', 'host/src/**/tools.rs', 'host/src/**/*_tools.rs', 'host/src/**/schema.rs', 'host/src/**/mcp.rs', 'host/src/mcp/**',
      'host/src/chat/calls/context/**', ...['context', 'mod', 'project', 'session', 'speech', 'sweep'].map((name) => `host/src/chat/calls/${name}.rs`), 'host/src/chat/context.rs', 'host/src/chat/outbox.rs', 'host/src/chat/reactions.rs', 'host/src/chat/naming.rs', 'host/src/chat/lead.rs', 'host/src/chat/artifacts.rs',
      'host/src/chat/team/assistant/**', 'host/src/chat/team/control/**', 'host/src/chat/team/conclusion.rs', 'host/src/chat/team/conclusion/**',
      'host/src/chat/team/cloud_mail.rs', 'host/src/chat/team/directory.rs', 'host/src/chat/team/mailbox.rs', 'host/src/chat/team/ceilings.rs',
      'host/src/chat/rounds/opening.rs', 'host/src/chat/work/asks.rs', 'host/src/chat/work/dispatch.rs', 'host/src/chat/work/external.rs', 'host/src/chat/work/names.rs', 'host/src/chat/work/overlap.rs',
      'host/src/chat/work/steer.rs', 'host/src/chat/work/tasks.rs', 'host/src/chat/work/worktree.rs',
      'host/src/chat/memory/mod.rs', 'host/src/chat/memory/projects.rs', 'host/crates/memory/src/dream/**', 'host/crates/memory/src/compaction.rs', 'host/crates/memory/src/files/**',
      'host/src/agent/fallback/carry.rs', 'host/src/agent/fallback/carry/**', 'host/src/agent/bot/fallback/home.rs', 'host/src/agent/bot/fallback/handoff.rs', 'host/src/routines/kept.rs', 'host/src/routines/progress.rs',
      'host/src/screen/computer.rs', 'host/src/screen/lock.rs', 'host/src/screen/login.rs', 'host/src/browser/**', 'host/crates/browser/**', 'host/crates/computer/**', ...['answers', 'mod', 'wire'].map((name) => `host/src/sandbox/proxy/${name}.rs`),
      'host/src/remote_work/copy.rs', 'host/src/remote_work/folder.rs', 'host/src/remote_work/home.rs', 'host/src/remote_work/jobs.rs', 'host/src/remote_work/notice.rs',
      // What a terminal command prints.
      'host/src/main.rs', 'host/src/*_cli.rs', 'host/src/*_cli/**', 'host/src/service/**', 'host/crates/agent/src/node.rs', 'host/crates/network/**',
    ],
    translators: new Set(),
    speaks: new Set(),
    fills: new Set(),
    shows: {},
    labels: [],
    sets: [],
    says: { 'Words.Ours': [0], 'Words.of': [0], notice: [0, 2], confirm: [4, 5], fail_step: [2], note_fatal: [0], 'Window.new': [1], 'Window.note': [1, 2] },
    raises: new Set(['bail', 'anyhow', 'ensure']),
    keeps: new Set(['text', 'title', 'question', 'detail', 'label', 'warning', 'reason', 'error', 'activity', 'note', 'fix', 'setup', 'gaps', 'fastModeIssue']),
    // The field of a struct that holds a name: an agent's, a model's.
    names: 'name',
  },
]

/**
 * What is read by its place in a file: a `phrase` a person sees, though no code of the apps has it.
 *
 * First what a system reads from the package by itself, which the build translates. Android: a `<string>` (`TranslatedStrings`
 * in `apps/android/app/build.gradle.kts`), which an attribute that shows a text should name. iOS (`tools/apple-package-texts.py`):
 * why a permission is asked for, and the texts of an App Intent, but not of one that is never shown. The desktop
 * (`apps/desktop/tools/package-texts.cjs`): why macOS asks for a permission, and what the Windows installer says.
 */
const WRITTEN = [
  {
    files: ['apps/android/app/src/main/AndroidManifest.xml', 'apps/android/app/src/main/res/**/*.xml'],
    phrase: /(?<=<string name="\w+">)[^<]+/g,
    literal: /(?<=\sandroid:(?:label|text|title|hint|description|contentDescription)=")[^"@?][^"]*/g,
    home: 'a <string> of res/values/strings.xml',
  },
  { files: ['apps/project.yml', 'apps/desktop/electron-builder.yml'], phrase: /(?<=UsageDescription: ).+/g },
  {
    files: ['apps/desktop/resources/installer.nsh'],
    phrase: /(?<=^LangString \w+ 1033 ").+(?="$)/gm,
    // Any part of a box's text that stands beside its strings.
    literal: /(?<=\bMessageBox \S+ "(?:[^"]*(?:\)|\$\\\w))?)[^"$]+/g,
    home: 'a LangString 1033 at the top of the file',
  },
  {
    files: PHONES.swift.files,
    of: 'import AppIntents',
    hidden: /^struct .+\{\n(?:(?!\}).*\n)*? +static let isDiscoverable = false\n(?:(?!\}).*\n)*\}/gm,
    phrase: /(?<=(?:: (?:LocalizedStringResource|TypeDisplayRepresentation) = |\b(?:IntentDescription|Summary|needsValueError)\(|\b(?:title|requestValueDialog|dialog|shortTitle): )")(?:[^"\\]|\\.)+|(?:[^"\\]|\\.)*\\\(\.applicationName\)(?:[^"\\]|\\.)*/g,
  },
  {
    // A sentence Codync Cloud or a private relay answers with, which the apps look up. SQL and settings start in capitals, a
    // comment with its mark, and what a cloud assistant reads stays its own.
    files: ['cloud/src/**/*.ts', 'private-relay/src/**/*.ts'],
    except: ['cloud/src/routes/assistant*.ts'],
    phrase: /(?<=^(?!\s*(?:\/\/|\/?\*)).*(["'`]))(?:[A-Z](?![A-Z])|\$\{)(?:(?!\1)[^\\\n]|\\.)* (?:(?!\1)[^\\\n]|\\.)*[.!?](?=\1)/gm,
    place: /\$\{[^}]*\}/g,
  },
]

/** Xcode's own previews of the widgets, with made-up data. */
const PREVIEWS = 'apps/ios/Widgets/WidgetPreviews.swift'

/**
 * The reason that lets a text stay as it is: on its line or that of the place that shows it, or by itself on the one above.
 * In Rust, where whole functions write what only agents read, one above a function, list or statement holds for all in it.
 */
const EXCUSE = /\/\/.*interface-text-ok: \S/

/** repo-lint's check: `file:line: what is wrong` for each text, in the apps the change touches. */
export function interfaceText(src) {
  if (!src.exists(CATALOG)) return []
  const phrases = new Phrases(src.read(CATALOG))
  return [...new Set([...CLIENTS.flatMap((client) => inSources(src, client, phrases)), ...WRITTEN.flatMap((part) => inFiles(src, part, phrases))])]
}

function inSources(src, client, phrases) {
  if (!src.list([...client.files, CATALOG]).length) return []
  const flow = new TextFlow(src.readAll(src.tree(client.files).filter((file) => file !== PREVIEWS)), client)
  const skipped = new Set(client.except ? src.tree(client.except) : [])
  const found = new Map()
  const add = ({ node, by = [] }, said, card) => {
    // A file agents read may still ask the person: what its card says is theirs.
    if (found.has(node) || [node, ...by].some((at) => (!card && skipped.has(at.source.file)) || excused(at)) || (client.names && fieldOf(node) === client.names)) return
    found.set(node, { file: node.source.file, line: node.source.line(node.start), said })
  }
  const missing = (text, parts, card) => phrases.missing(text, parts).forEach(({ said, ...piece }) => add(piece, `${quoted(said)} is in no catalog`, card))
  for (const { by, call, texts } of shown(flow, client)) {
    if (!texts.length || excused(call)) continue
    const place = `${by}, ${call.source.file.split('/').at(-1)}:${call.source.line(call.start)}`
    // `/plan` is what someone types, though `plan` alone reads like a word.
    for (const text of texts) {
      const { words, sentence = words, unwritten } = text
      if (unwritten || (worded(sentence) && worded(words))) add(text, `${unwritten ?? quoted(words)} is shown untranslated (${place})`)
    }
  }
  for (const { texts, parts } of translated(flow, client)) {
    for (const text of texts.filter(({ unwritten }) => !unwritten)) {
      if (client.lines && !parts && keyLine(text.words)) add(text, `${quoted(text.words)} is a line of keys: draw it with \`${[...client.lines][0]}\``)
      else missing(text, parts)
    }
  }
  for (const { by, call, texts } of filled(flow, client)) {
    const place = `${by}, ${call.source.file.split('/').at(-1)}:${call.source.line(call.start)}`
    for (const text of texts) if (text.unwritten) add(text, `${text.unwritten} is shown untranslated (${place})`)
  }
  for (const { at, texts, card } of said(flow, client)) {
    if (texts.length && !excused(at)) for (const text of texts) if (!text.unwritten) missing(text, false, card)
  }
  for (const text of flow.sentences(client)) {
    if (text.part && phrases.within(text.words)) continue
    // A line of parts can be a phrase, or each of them.
    if (phrases.missing(text).length) missing(text, Boolean(client.lines))
  }
  return [...found.values()].sort((a, b) => a.file.localeCompare(b.file) || a.line - b.line).map(({ file, line, said }) => `${file}:${line}: ${said}`)
}

function inFiles(src, { files, except = [], of = '', hidden, phrase, place, literal, home }, phrases) {
  if (!src.list([...files, CATALOG]).length) return []
  const skipped = new Set(src.tree(except))
  return src.readAll(src.tree(files).filter((file) => !skipped.has(file))).filter(({ text }) => text.includes(of)).flatMap(({ file, text }) => {
    const read = hidden ? text.replace(hidden, (part) => part.replace(/.+/g, '')) : text
    const wrong = (pattern, said, right = () => false) => [...read.matchAll(pattern)].flatMap(({ 0: written, index }) => {
      // A shortcut's place is `\(\.$bot)` in Swift and `${bot}` in the package; any other holds a name.
      const words = (place ? written.replace(place, HOLE) : written).replaceAll('&amp;', '&').replaceAll("\\'", "'").replace(/\\\(\\?\.\$?(\w+)\)/g, '${$1}').replace(/\\\(.+?\)/g, HOLE)
      return worded(words.replaceAll('${', '{')) && !right(words) ? [`${file}:${read.slice(0, index).split('\n').length}: ${quoted(words)} is ${said}`] : []
    })
    return [
      ...wrong(phrase, 'in no catalog', (words) => phrases.written(words)),
      ...(literal ? wrong(literal, `shown untranslated (make it ${home})`) : []),
    ]
  })
}

/** Whether a reason stands beside a text, or beside the place that shows it. */
function excused(node) {
  const { source, start } = node
  const lines = source.text.split('\n')
  const above = (at) => /^\s*\/\//.test(lines[at - 1]) && EXCUSE.test(lines[at - 1])
  const at = source.line(start) - 1
  if (EXCUSE.test(lines[at]) || above(at)) return true
  if (source.language !== 'rust') return false
  for (let level = node.parent; level; level = level.parent) {
    const [first] = source.split(level.tokens).find((part) => part[0].start <= start && start < part.at(-1).end) ?? []
    if (first && above(source.line(first.start) - 1)) return true
  }
  return false
}

/** The field of a struct that a string is written for: `name` in `Harness { name: "Claude Code" }`. */
function fieldOf({ parent, start }) {
  const at = parent.tokens.findIndex((token) => token.start === start)
  return parent.tokens[at - 1]?.text === ':' ? parent.tokens[at - 2].text : undefined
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
  return itemsOf(node).flatMap((tokens) => {
    const value = unlabelled(node.source, tokens)
    const slot = value === tokens ? place : tokens[0].text
    if (value === tokens || language === 'kotlin') place++
    return slots.includes(slot) ? [value] : []
  })
}

/** The host's approval card before it is shown: `Ask { title: …, detail: … }`. */
const ASKS = 'Ask'

/** What the host's alerts say, and the fields of what it keeps and sends that hold words: `json!({"text": …})`, `data["text"] = …`. */
function* said(flow, { says = {}, keeps }) {
  // A lone word in lower case is one the computer keeps for itself.
  const words = /[^ ] [^ ]|^[A-Z][a-z]/
  const texts = (level, value) => flow.texts({ level }, value).filter((text) => words.test(text.words))
  for (const [name, slots] of Object.entries(says)) {
    const [call, owner] = name.split('.').reverse()
    for (const { node, on } of flow.calls.get(call) ?? []) {
      if (owner && on?.at(-1)?.text !== owner) continue
      const parts = itemsOf(node)
      for (const slot of slots) if (parts[slot]) yield { at: node, texts: texts(node, parts[slot]), card: name === 'confirm' }
    }
  }
  if (!keeps) return
  const look = function* (level) {
    for (const [i, { node }] of level.tokens.entries()) {
      if (!node) continue
      const field = (tokens) => tokens[0]?.text === 'string' && keeps.has(tokens[0].node?.words)
      if (node.kind === '{') {
        // What an object holds is looked at by itself.
        const asks = level.tokens[i - 1]?.text === ASKS
        for (const part of itemsOf(node)) if ((field(part) || (asks && keeps.has(part[0]?.text))) && part[1]?.text === ':' && part[2]?.text !== '{') yield { at: part[0].node ?? { source: level.source, start: part[0].start, parent: node }, texts: texts(node, part.slice(2)), card: asks }
      } else if (node.kind === '[' && node.tokens.length === 1 && field(node.tokens) && level.tokens[i + 1]?.text === '=') {
        yield { at: node, texts: texts(level, level.source.split(level.tokens.slice(i + 2))[0] ?? []) }
      }
      yield* look(node)
    }
  }
  for (const { root } of flow.sources) yield* look(root)
}

/** What a phrase that is translated by then is filled with: `fill(tr("Not here: {reason}"), "reason" to …)`. */
function* filled(flow, { translators, fills }) {
  for (const name of new Set([...fills].map((one) => one.split('.').at(-1)))) {
    for (const { node, on } of flow.calls.get(name) ?? []) {
      const [template, ...values] = itemsOf(node)
      if (!(fills.has(name) || fills.has(`${on?.at(-1)?.text}.${name}`)) || !translators.has(lastStep(template ?? []).name)) continue
      yield { by: name, call: node, texts: values.flatMap((value) => flow.texts({ level: node }, value, 1)) }
    }
  }
}

/** What each call of a translator is given. One that builds its own sentence uses it for what it can't read. */
function* translated(flow, { translators, lines, speaks }) {
  for (const name of translators) {
    for (const { node, level } of flow.calls.get(name) ?? []) {
      if (speaks.has(enclosing(level, 'function')?.name)) continue
      const [first] = itemsOf(node)
      if (first) yield { texts: flow.texts({ level: node }, first), parts: lines?.has(name) }
    }
  }
}
