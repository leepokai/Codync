// The check for untranslated interface text on the phones: node tools/interface-text-test.mjs. Each case is an app of a few
// lines, held only in memory, and what the check says about it.
import assert from 'node:assert/strict'
import { matchesGlob } from 'node:path'
import { test } from 'node:test'
import { interfaceText } from './interface-text.mjs'
import { CATALOG } from './phrases.mjs'

const PHRASES = ['New bot', 'No bots yet', 'Working', 'Offline', 'Try again', '{name} is {status}.', 'Connect {host} first.', '{count} bots', 'Its status: {status}', "Couldn't open the file."]
const catalog = JSON.stringify(Object.fromEntries(PHRASES.map((phrase) => [phrase, phrase])))
const FOLDERS = { kt: 'apps/android/app/src/main/kotlin/com/codync/android/', swift: 'apps/ios/Views/', xml: 'apps/android/app/src/main/' }

/** What the check says about an app of `files` (`{ 'Screen.kt': text }`): `Screen.kt:2: …`. */
function said(files, changed) {
  const app = { [CATALOG]: catalog }
  for (const [name, text] of Object.entries(files)) app[FOLDERS[name.split('.').at(-1)] + name] = text
  const among = (names) => (globs) => names.filter((file) => globs.some((glob) => matchesGlob(file, glob)))
  const src = {
    exists: (file) => file in app,
    list: among(changed ?? Object.keys(app)),
    tree: among(Object.keys(app)),
    read: (file) => app[file],
    readAll: (names) => names.map((file) => ({ file, text: app[file] })),
  }
  return interfaceText(src).map((line) => Object.values(FOLDERS).reduce((left, folder) => left.replace(folder, ''), line))
}
const kotlin = (text) => said({ 'Screen.kt': text })
const swift = (text) => said({ 'Screen.swift': text })
const passes = (found) => assert.deepEqual(found, [])

test('a text shown without the translator fails where it is written, and one given to it passes', () => {
  assert.deepEqual(kotlin('@Composable fun Screen() {\n    Text("New bot")\n}'), ['Screen.kt:2: "New bot" is shown untranslated (Text, Screen.kt:2)'])
  assert.deepEqual(swift('struct Screen: View {\n    var body: some View { Text("New bot") }\n}'), ['Screen.swift:2: "New bot" is shown untranslated (Text, Screen.swift:2)'])
  passes(kotlin('@Composable fun Screen() { Text(tr("New bot")) }'))
  passes(swift('struct Screen: View { var body: some View { Text(L10n.tr("New bot")) } }'))
})

test('a text given to the translator has to be a phrase of the catalogs, with its places filled or not', () => {
  assert.deepEqual(kotlin('@Composable fun Screen() { Text(tr("Nothing here")) }'), ['Screen.kt:1: "Nothing here" is in no catalog'])
  passes(kotlin('@Composable fun Screen(host: String) { Text(fill(tr("Connect {host} first."), "host" to host)) }'))
  passes(kotlin('@Composable fun Screen(host: String) { Text(tr("Connect $host first.")) }'))
  assert.deepEqual(kotlin('@Composable fun Screen(host: String) { Text(tr("Open $host first.")) }'), ['Screen.kt:1: "Open … first." is in no catalog'])
  passes(swift('func line(_ host: String) -> String { L10n.fill(L10n.tr("Connect {host} first."), ["host": host]) }'))
})

test('names, numbers, addresses and paths have nothing to translate', () => {
  for (const words of ['Codync', 'Claude Code', '· 12 MB', 'https://codync.dev/docs', '~/.codync/config.toml', '$count / $total']) passes(kotlin(`@Composable fun Screen(count: Int, total: Int) { Text("${words}") }`))
})

test('every text of a choice counts, on one line or on the next', () => {
  const both = (found) => assert.deepEqual(found.map((line) => /"(.*?)"/.exec(line)[1]), ['Working', 'Offline'])
  both(kotlin('@Composable fun Screen(on: Boolean) { Text(if (on) "Working" else "Offline") }'))
  both(kotlin('@Composable fun Screen(on: Boolean) {\n    val state = if (on)\n        "Working"\n    else "Offline"\n    Text(state)\n}'))
  both(kotlin('@Composable fun Screen(on: Boolean) {\n    Text(when {\n        on -> "Working"\n        else -> "Offline"\n    })\n}'))
  both(kotlin('@Composable fun Screen(name: String?, on: Boolean) {\n    Text(when {\n        name != null -> name\n        on -> "Working"\n        else -> "Offline"\n    })\n}'))
  both(kotlin('@Composable fun Screen(bot: Bot) {\n    Text(when (val state = bot.state) {\n        1 -> "Working"\n        else -> "Offline"\n    })\n}'))
  both(swift('struct Screen: View {\n    let on: Bool\n    var body: some View { Text(on ? "Working" : "Offline") }\n}'))
  both(swift('struct Screen: View {\n    let on: Bool\n    var state: String {\n        switch on {\n        case true: "Working"\n        case false: "Offline"\n        }\n    }\n    var body: some View { Text(state) }\n}'))
})

test('a choice between a text and its translation tells someone\'s words from the app\'s', () => {
  const group = (label) => `class Group(val title: String, val named: Boolean)\nval groups = listOf(Group("Design team", true))\n@Composable fun Head(group: Group) { Text(${label}) }`
  passes(kotlin(group('if (group.named) group.title else tr(group.title)')).filter((line) => !line.includes('in no catalog')))
  assert.deepEqual(kotlin(group('group.title')), ['Screen.kt:2: "Design team" is shown untranslated (Text, Screen.kt:3)'])
})

test('a text is found in the file that writes it, far from the view that shows it', () => {
  const view = '@Composable fun Head() { Text(Labels.title) }'
  assert.deepEqual(said({ 'Labels.kt': 'object Labels {\n    val title = "New bot"\n}', 'Head.kt': view }), ['Labels.kt:2: "New bot" is shown untranslated (Text, Head.kt:1)'])
  assert.deepEqual(said({ 'Head.swift': 'struct Head: View {\n    let title: String\n    var body: some View { Text(title) }\n}', 'Page.swift': 'struct Page: View {\n    var body: some View { Head(title: "New bot") }\n}' }),
    ['Page.swift:2: "New bot" is shown untranslated (Text, Head.swift:3)'])
})

test('a component decides for its callers: one that translates what it is given takes phrases', () => {
  assert.deepEqual(kotlin('@Composable fun Row(title: String) { Text(title) }\n@Composable fun Screen() { Row("New bot") }'), ['Screen.kt:2: "New bot" is shown untranslated (Text, Screen.kt:1)'])
  passes(kotlin('@Composable fun Row(title: String) { Text(tr(title)) }\n@Composable fun Screen() { Row("New bot") }'))
  assert.deepEqual(kotlin('@Composable fun Row(title: String) { Text(tr(title)) }\n@Composable fun Screen() { Row("Nothing here") }'), ['Screen.kt:2: "Nothing here" is in no catalog'])
  // One of the app's own with a name the system has too is followed the same way.
  passes(kotlin('@Composable fun Text(words: String) { BasicText(tr(words)) }\n@Composable fun Screen() { Text("New bot") }'))
})

test('what is filled into a phrase is a text of its own', () => {
  const sentence = (status) => `@Composable fun Screen(name: String, on: Boolean) { Text(fill(tr("{name} is {status}."), "name" to name, "status" to ${status})) }`
  assert.deepEqual(kotlin(sentence('if (on) "Working" else tr("Offline")')), ['Screen.kt:1: "Working" is shown untranslated (Text, Screen.kt:1)'])
  passes(kotlin(sentence('tr(if (on) "Working" else "Offline")')))
})

test('a text given to the translator is looked up with what fills it in, as the translator does', () => {
  assert.deepEqual(kotlin('@Composable fun Screen(host: String?) {\n    val name = host ?: "Your computer"\n    Text(tr("Connect $name first."))\n}'), ['Screen.kt:2: "Connect Your computer first." is in no catalog'])
  assert.deepEqual(kotlin('@Composable fun Screen(on: Boolean) { Text(tr("Working" + if (on) " ✓" else "")) }'), ['Screen.kt:1: "Working ✓" is in no catalog'])
  passes(kotlin('@Composable fun Screen(on: Boolean) { Text(tr("Working") + if (on) " ✓" else "") }'))
  // The place of a status takes a phrase.
  passes(kotlin('@Composable fun Screen(on: Boolean) { Text(tr("Its status: ${if (on) "Working" else "Offline"}")) }'))
  // What a function leaves with fills in nothing.
  passes(kotlin('fun line(host: String?): String {\n    val name = host ?: return "Offline"\n    return "Connect $name first."\n}\n@Composable fun Screen(host: String?) { Text(tr(line(host))) }'))
})

test('a word made of an id with a capital is a text', () => {
  const ids = (text) => `@Composable fun Screen() { for (id in listOf("working", "asleep")) Text(${text}) }`
  assert.deepEqual(kotlin(ids('id.replaceFirstChar(Char::uppercase)')), ['Screen.kt:1: "Working" is shown untranslated (Text, Screen.kt:1)', 'Screen.kt:1: "Asleep" is shown untranslated (Text, Screen.kt:1)'])
  assert.deepEqual(kotlin(ids('tr(id.replaceFirstChar(Char::uppercase))')), ['Screen.kt:1: "Asleep" is in no catalog'])
  // Which ids there are isn't always written.
  assert.deepEqual(kotlin('@Composable fun Screen(id: String) { Text(id.replaceFirstChar(Char::uppercase)) }'), ['Screen.kt:1: an id with a capital is shown untranslated (Text, Screen.kt:1)'])
  assert.deepEqual(swift('struct Screen: View {\n    let id: String\n    var body: some View { Text(id.capitalized) }\n}'), ['Screen.swift:3: an id with a capital is shown untranslated (Text, Screen.swift:3)'])
  passes(kotlin('@Composable fun Screen(id: String) { Text(tr(id.replaceFirstChar(Char::uppercase))) }'))
})

test('a text stays the text through a list, a function that shortens it and a builder', () => {
  const one = (code) => assert.deepEqual(kotlin(code).map((line) => /"(.*?)"/.exec(line)[1]), ['New bot'], code)
  one('fun short(text: String): String {\n    return text.take(20)\n}\n@Composable fun Screen() { Text(short("New bot")) }')
  one('@Composable fun Screen() { listOf("New bot").forEach { Text(it) } }')
  one('val rows = listOf("a" to "New bot")\n@Composable fun Screen() { for ((id, title) in rows) Text(title) }')
  one('@Composable fun Screen() { for ((i, title) in listOf("New bot").withIndex()) Text(title) }')
  one('val TITLES = mapOf("bot" to "New bot")\n@Composable fun Screen(id: String) { Text(TITLES[id]) }')
  one('@Composable fun Screen() { Text(buildAnnotatedString { append("New bot") }) }')
  one('@Composable fun Screen(name: String?) { Text(name ?: "New bot") }')
  passes(kotlin('@Composable fun Screen() { Text(listOf("Working", "Offline").joinToString(" · ") { tr(it) }) }'))
})

test('labels, notifications and shortcuts are read or heard too', () => {
  assert.deepEqual(kotlin('@Composable fun Screen() { Icon(image, contentDescription = "New bot") }'), ['Screen.kt:1: "New bot" is shown untranslated (Icon, Screen.kt:1)'])
  assert.deepEqual(kotlin('fun post(builder: Builder) { builder.setContentTitle("New bot") }'), ['Screen.kt:1: "New bot" is shown untranslated (setContentTitle, Screen.kt:1)'])
  assert.deepEqual(kotlin('@Composable fun Screen() { Box(Modifier.semantics { stateDescription = "Working" }) }'), ['Screen.kt:1: "Working" is shown untranslated (stateDescription =, Screen.kt:1)'])
  assert.deepEqual(kotlin('@Composable fun Screen() { Box(Modifier.semantics { onLongClick("New bot") { true } }) }'), ['Screen.kt:1: "New bot" is shown untranslated (onLongClick, Screen.kt:1)'])
  assert.deepEqual(swift('struct Screen: View { var body: some View { Orb().accessibilityLabel("Working") } }'), ['Screen.swift:1: "Working" is shown untranslated (accessibilityLabel, Screen.swift:1)'])
})

test('a state shows what each change of it says', () => {
  const state = (text) => `data class State(val notice: String? = null)\nclass Model {\n    fun fail(state: State) = state.copy(notice = "Try again")\n}\n@Composable fun Screen(state: State) { ${text} }`
  assert.deepEqual(kotlin(state('Text(state.notice)')), ['Screen.kt:3: "Try again" is shown untranslated (Text, Screen.kt:5)'])
  passes(kotlin(state('Text(tr(state.notice))')))
})

test('the message of a failure is translated where it shows', () => {
  const caught = (text) => `class Model {\n    var error = ""\n    fun load() {\n        try { read() } catch (failure: Exception) { error = failure.message.orEmpty() }\n    }\n}\n@Composable fun Screen(model: Model) { ${text} }`
  assert.deepEqual(kotlin(caught('Text(model.error)')), ['Screen.kt:7: what a failure says is shown untranslated (Text, Screen.kt:7)'])
  passes(kotlin(caught('Text(tr(model.error))')))
  // Its name says what a value keeps, wherever that comes from.
  assert.deepEqual(kotlin('@Composable fun Screen(loadFailure: String?) { Text(loadFailure) }'), ['Screen.kt:1: what a failure says is shown untranslated (Text, Screen.kt:1)'])
  passes(kotlin('@Composable fun Screen(loadFailure: String?) { Text(tr(loadFailure)) }'))
})

test('a sentence is a phrase wherever it is written, except in a log', () => {
  const gone = ['Screen.kt:1: "The file is gone." is in no catalog']
  assert.deepEqual(kotlin('fun read() { throw IOException("The file is gone.") }'), gone)
  assert.deepEqual(kotlin('fun read(failed: (String) -> Unit) { failed("The file is gone.") }'), gone)
  assert.deepEqual(kotlin('fun read(failed: (String) -> Unit) { failed("Couldn\'t read it: ${error.message}") }'), ['Screen.kt:1: "Couldn\'t read it: …" is in no catalog'])
  passes(kotlin('fun read() { throw IOException("Couldn\'t open the file.") }'))
  passes(kotlin('fun read() { throw IOException("Couldn\'t open " +\n    "the file.") }'))
  passes(kotlin('fun read() { Log.w(TAG, "The file is gone.") }'))
  passes(swift('func read() { Logger(subsystem: "codync", category: "file").error("The file is gone.") }'))
  // Without its period it is for a log, whoever writes it there.
  passes(kotlin('fun read() { require(size > 0) { "Unexpected size $size" } }'))
  assert.deepEqual(swift('enum Failure: LocalizedError {\n    case gone\n    var errorDescription: String? { "The file is gone." }\n}'), ['Screen.swift:3: "The file is gone." is in no catalog'])
})

test('a Swift enum carries its text to the case that unwraps it', () => {
  const phase = (text) => `enum Phase {\n    case idle\n    case failed(String)\n}\nstruct Screen: View {\n    @State var phase = Phase.idle\n    func fail() { phase = .failed("Try again") }\n    var body: some View {\n        if case let .failed(message) = phase { ${text} }\n    }\n}`
  assert.deepEqual(swift(phase('Text(message)')), ['Screen.swift:7: "Try again" is shown untranslated (Text, Screen.swift:9)'])
  passes(swift(phase('Text(L10n.tr(message))')))
})

test("a Swift enum's raw value is a text where it is shown: what its cases are written as", () => {
  const shapes = (text) => `struct Card: View {\n    enum Shape: String, CaseIterable { case bar = "Working", line = "Nothing here" }\n}\nstruct Screen: View {\n    var body: some View { ForEach(Card.Shape.allCases, id: \\.self) { shape in ${text} } }\n}`
  assert.deepEqual(swift(shapes('Text(shape.rawValue)')), ['"Working"', '"Nothing here"'].map((words) => `Screen.swift:2: ${words} is shown untranslated (Text, Screen.swift:5)`))
  assert.deepEqual(swift(shapes('Text(L10n.tr(shape.rawValue))')), ['Screen.swift:2: "Nothing here" is in no catalog'])
  assert.deepEqual(swift(shapes('Text(shape.rawValue)').replace(' = "Working"', '')).at(0), 'Screen.swift:2: "bar" is shown untranslated (Text, Screen.swift:5)')
  // Which cases there are isn't always written.
  assert.deepEqual(swift('func row(_ style: Library.Style) -> some View { Text(style.rawValue) }'), ['Screen.swift:1: a raw value is shown untranslated (Text, Screen.swift:1)'])
  passes(swift('func row(_ style: Library.Style) -> some View { Text(L10n.tr(style.rawValue)) }'))
})

test('a member is found after one of an optional type, and through a member of its own type', () => {
  assert.deepEqual(swift('struct Row {\n    var icon: String?\n    var title: String { "New bot" }\n}\nstruct Screen: View {\n    let row: Row\n    var body: some View { Text(row.title) }\n}'), ['Screen.swift:3: "New bot" is shown untranslated (Text, Screen.swift:7)'])
  assert.deepEqual(kotlin('class Row(val name: String) {\n    val title get() = "New bot"\n}\nclass Page(val row: Row) {\n    val head: String get() = row.title\n}\n@Composable fun Screen(page: Page) { Text(page.head) }'), ['Screen.kt:2: "New bot" is shown untranslated (Text, Screen.kt:7)'])
})

test('strings of every kind are read: raw ones, long ones, and ones inside what a string fills in', () => {
  assert.deepEqual(swift('struct Screen: View { var body: some View { Text(#"New bot"#) } }'), ['Screen.swift:1: "New bot" is shown untranslated (Text, Screen.swift:1)'])
  assert.deepEqual(kotlin('@Composable fun Screen() { Text("""\n    New bot\n""") }'), ['Screen.kt:1: "New bot" is shown untranslated (Text, Screen.kt:1)'])
  assert.deepEqual(kotlin('@Composable fun Screen(on: Boolean) { Text("12 ${if (on) "Working" else ""}") }'), ['Screen.kt:1: "Working" is shown untranslated (Text, Screen.kt:1)'])
  passes(kotlin('// Text("New bot")\n/* Text("New bot") */\nval quote = \'"\'\nval url = "https://codync.dev" // Text("New bot")'))
})

test('a reason lets a text stay, beside it or beside the place that shows it; a mark without one does not', () => {
  passes(kotlin('@Composable fun Screen() {\n    // interface-text-ok: what the launcher prints\n    Text("New bot")\n}'))
  passes(kotlin('object Labels {\n    val title = "New bot" // interface-text-ok: a sample\n}\n@Composable fun Screen() { Text(Labels.title) }'))
  passes(kotlin('object Labels { val title = "New bot" }\n@Composable fun Screen() {\n    Text(Labels.title) // interface-text-ok: a sample\n}'))
  assert.equal(kotlin('@Composable fun Screen() {\n    // interface-text-ok:\n    Text("New bot")\n}').length, 1)
  // One at the end of a line is for that line.
  assert.equal(kotlin('@Composable fun Screen() {\n    val size = 1 // interface-text-ok: a sample\n    Text("New bot")\n}').length, 1)
})

test("a text of Android's own files is a string of a catalog's phrase", () => {
  passes(said({ 'res/values/strings.xml': '<resources>\n    <string name="offline">Couldn\\\'t open the file.</string>\n</resources>', 'AndroidManifest.xml': '<service android:label="@string/offline" android:name="Tile" />' }))
  assert.deepEqual(said({ 'res/values/strings.xml': '<resources>\n    <string name="offline">Nothing here</string>\n</resources>' }), ['res/values/strings.xml:2: "Nothing here" is in no catalog'])
  assert.deepEqual(said({ 'AndroidManifest.xml': '<service\n    android:label="New bot" />\n<receiver android:label="Codex" />' }), ['AndroidManifest.xml:2: "New bot" is shown untranslated (make it a <string> of res/values/strings.xml)'])
})

test('a commit that touches no app and no catalog is not held up by either', () => {
  const app = { 'Screen.kt': '@Composable fun Screen() { Text("New bot") }' }
  passes(said(app, ['web/page.tsx']))
  assert.equal(said(app, [`${FOLDERS.kt}Screen.kt`]).length, 1)
  assert.equal(said(app, [CATALOG]).length, 1)
})
