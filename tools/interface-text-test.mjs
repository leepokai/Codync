// The check for untranslated interface text on the phones, in the terminal and in what the computer or its screen helper sends
// them: node tools/interface-text-test.mjs. Each case is an app of a few lines, held only in memory, and what the check says about it.
import assert from 'node:assert/strict'
import { matchesGlob } from 'node:path'
import { test } from 'node:test'
import { interfaceText } from './interface-text.mjs'
import { CATALOG } from './phrases.mjs'
import { Settled } from './settled.mjs'

const PHRASES = ['New bot', 'No bots yet', 'Working', 'Working · read only', 'Offline', 'Try again', '{name} is {status}.', 'Connect {host} first.', '{count} bots', 'Its status: {status}', "Couldn't open the file.", 'Not here: {reason}', 'Its words:\n{text}', 'Talk to ${bot}']
const catalog = JSON.stringify(Object.fromEntries(PHRASES.map((phrase) => [phrase, phrase])))
const FOLDERS = { kt: 'apps/android/app/src/main/kotlin/com/codync/android/', swift: 'apps/ios/Views/', rs: 'host/src/tui/', xml: 'apps/android/app/src/main/', nsh: 'apps/desktop/resources/' }

/** What the check says about an app of `files` (`{ 'Screen.kt': text }`, one of the host's own or the project by its whole path): `Screen.kt:2: …`. */
function said(files, changed) {
  const app = { [CATALOG]: catalog }
  for (const [name, text] of Object.entries(files)) app[/^(host|apps|cloud|private-relay)\//.test(name) ? name : FOLDERS[name.split('.').at(-1)] + name] = text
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
const rust = (text) => said({ 'screen.rs': text })
/** A page of the terminal that draws `text`. */
const page = (text, before = '') => rust(`${before}fn page(buf: &mut Buffer, on: bool) {\n    buf.set_string(0, 0, ${text}, Style::new());\n}`)
/** What the computer writes with `text`, in a file whose texts the apps show. */
const host = (text, file = 'host/src/card.rs') => said({ [file]: text }).map((line) => line.replace('host/src/', ''))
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
  assert.deepEqual(kotlin(caught('Text(model.error)')), ['Screen.kt:7: what a failure or the computer says is shown untranslated (Text, Screen.kt:7)'])
  passes(kotlin(caught('Text(tr(model.error))')))
  // Its name says what a value keeps, wherever that comes from.
  assert.deepEqual(kotlin('@Composable fun Screen(loadFailure: String?) { Text(loadFailure) }'), ['Screen.kt:1: what a failure or the computer says is shown untranslated (Text, Screen.kt:1)'])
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

test('the terminal shows a text through a match, a loop, a closure and a value further up', () => {
  const one = (found) => assert.deepEqual(found.map((line) => /"(.*?)"/.exec(line)[1]), ['Working'], found.join('\n'))
  assert.deepEqual(page('"New bot"'), ['screen.rs:2: "New bot" is shown untranslated (set_string, screen.rs:2)'])
  passes(page('tr("New bot")'))
  one(page('match on { true => "Working", false => "" }'))
  one(page('state(on).as_deref().unwrap_or("")', 'fn state(on: bool) -> Option<String> {\n    let words = if on { "Working" } else { return None };\n    Some(words.to_owned())\n}\n'))
  one(rust('const ROWS: [(&str, char); 1] = [("Working", \'w\')];\nfn page(buf: &mut Buffer) {\n    for (y, (label, key)) in ROWS.iter().enumerate() {\n        buf.set_string(key, y, label, Style::new());\n    }\n}'))
  one(rust('fn page(buf: &mut Buffer) {\n    let rows = ["Working"].iter().map(|label| Line::from(*label));\n}'))
  // A second `let` hides the first.
  one(rust('fn page(buf: &mut Buffer) {\n    let text = "Working";\n    buf.set_string(0, 0, text, Style::new());\n    let text = tr("Offline");\n    buf.set_string(0, 1, text, Style::new());\n}'))
})

test('the terminal follows a text through the ways Rust hands one on', () => {
  const finds = (text, before) => assert.deepEqual(page(text, before).map((line) => /"(.*?)"/.exec(line)?.[1]), ['New bot'], text)
  finds('&name(on)', 'fn name(on: bool) -> &\'static str {\n    if let Some(name) = own(on) { name } else { "New bot" }\n}\n')
  finds('&name(on)', 'fn name(on: bool) -> String {\n    let kind = match on {\n        true => { return "New bot".into(); }\n        false => 1,\n    };\n    kind.to_string()\n}\n')
  finds('&names(on).join(" ")', 'fn names(on: bool) -> Vec<String> { ["New bot"].iter().map(|name| (*name).to_owned()).collect::<Vec<_>>() }\n')
  finds('NAME.trim_end_matches(\'.\')', 'const NAME: &str = "New bot";\n')
  finds('NAME.lines().find(|line| !line.is_empty()).unwrap_or_default()', 'const NAME: &str = "New bot";\n')
  // A closure kept in a name is a function by that name, whose words are what each caller gives it.
  assert.deepEqual(rust('fn page(buf: &mut Buffer) {\n    let mut line = |text: &str| buf.set_string(0, 0, text, Style::new());\n    line("New bot");\n    line(&tr("Working"));\n}'), ['screen.rs:3: "New bot" is shown untranslated (set_string, screen.rs:2)'])
  // A name is what it was last given where it stands: the one of an `if let` ends with its block.
  finds('name', 'fn other(on: Option<&str>) { if let Some(name) = on { log(name); } }\nconst name: &str = "New bot";\n')
})

test('a function of ours goes before a library call of its name', () => {
  const drawn = rust('struct Card;\nimpl Card {\n    fn lines(&self) -> String { "New bot".into() }\n}\nfn page(buf: &mut Buffer, card: &Card) {\n    buf.set_string(0, 0, &card.lines(), Style::new());\n}')
  assert.deepEqual(drawn, ['screen.rs:3: "New bot" is shown untranslated (set_string, screen.rs:6)'])
})

test('a command, an id and a flag filled into a sentence are not words of it', () => {
  const by = (reason) => host(`fn tell(id: &str) { Words::Ours(&format!("Not here: {}", ${reason})); }`)
  passes(by('format!("app:{id}")'))
  assert.equal(by('"nobody asked it"').length, 1)
})

test('what a format! fills in is a text of its own, unless the whole is something to type', () => {
  assert.deepEqual(page('format!("{} · {name}", "Working")'), ['screen.rs:2: "Working" is shown untranslated (set_string, screen.rs:2)'])
  assert.deepEqual(page('format!("{state:<9}·")', 'fn unused() {}\n').length, 0)
  assert.deepEqual(rust('fn page(buf: &mut Buffer, on: bool) {\n    let state = if on { "Working" } else { "" };\n    buf.set_string(0, 0, format!("{state:<9}·"), Style::new());\n}'), ['screen.rs:2: "Working" is shown untranslated (set_string, screen.rs:3)'])
  passes(page('format!("/{}", "plan")'))
  passes(page('fill(&tr("Connect {host} first."), &[("host", name)])'))
})

test('in the terminal every text of words is a phrase, but for a log or to look for in another', () => {
  assert.deepEqual(rust('fn title() -> &\'static str {\n    "Nothing here"\n}'), ['screen.rs:2: "Nothing here" is in no catalog'])
  assert.deepEqual(rust('fn title(on: bool) -> &\'static str {\n    match on {\n        true => "Nothing here",\n        false => "New bot",\n    }\n}'), ['screen.rs:3: "Nothing here" is in no catalog'])
  for (const code of ['tracing::warn!("Nothing here")', 'read().expect("Nothing here")', 'line.contains("Nothing here")', 'line == "Nothing here"', 'matches!(line, "Nothing here" | "Nobody there")', 'unreachable!("Nothing here")']) {
    passes(rust(`fn read(line: &str) { ${code}; }`))
  }
  passes(rust('fn read(line: &str) -> bool {\n    match line {\n        "Nothing here" => true,\n        _ => false,\n    }\n}'))
})

test('what only the tests of a Rust crate read is left out, in a file or folder of its own too', () => {
  const says = 'const LINE: &str = "Nothing here";'
  passes(rust(`fn read() {}\n\n#[cfg(test)]\nmod tests {\n    ${says}\n}`))
  passes(said({ 'mod.rs': '#[cfg(test)]\nmod story;\n#[cfg(all(test, unix))]\npub(super) mod fit;', 'story.rs': says, 'fit/cut.rs': says }))
  passes(said({ 'view/pair.rs': '#[cfg(test)]\n#[path = "sizes.rs"]\nmod tests;', 'view/sizes.rs': says }))
  const found = ['view/story.rs:1: "Nothing here" is in no catalog']
  assert.deepEqual(said({ 'view/mod.rs': 'mod story;', 'view/story.rs': says }), found)
  assert.deepEqual(said({ 'mod.rs': '#[cfg(test)]\nmod story;\nmod view;', 'view/story.rs': says }), found)
  assert.deepEqual(rust(`#[cfg(test)]\nmod story;\n${says}`), ['screen.rs:3: "Nothing here" is in no catalog'])
})

test('each part of a line of keys is a phrase, or a key with what it does as its button says it', () => {
  const line = (words) => rust(`fn page() -> String {\n    keys("${words}")\n}`)
  passes(line('Try again · Offline'))
  passes(line('↵ try again · tab/⇧tab offline · ^k try again · esc'))
  assert.deepEqual(line('Try again · Nothing here · Offline'), ['screen.rs:2: "Nothing here" is in no catalog'])
  assert.deepEqual(line('j/k nothing here · esc try again'), ['screen.rs:2: "Nothing here" is in no catalog'])
  assert.deepEqual(line('space up/down · esc try again'), ['screen.rs:2: "Up/down" is in no catalog'], 'what a key does is no path')
  const drawn = (words) => page(`&tr("${words}")`)
  assert.deepEqual(drawn('esc try again'), ['screen.rs:2: "esc try again" is a line of keys: draw it with `keys`'], 'also with a phrase of its own')
  assert.deepEqual(line('Still offline'), ['screen.rs:2: "Still offline" is in no catalog'], 'a word is no key')
})

test('a name in the terminal means what stands nearest, or what its file imports', () => {
  const list = { 'list.rs': 'pub fn label() -> &\'static str { "Working" }', 'page.rs': 'fn page(buf: &mut Buffer, label: &str) { buf.set_string(0, 0, label, Style::new()); }' }
  passes(said(list))
  const imported = { ...list, 'page.rs': 'use super::list::label;\nfn page(buf: &mut Buffer) { buf.set_string(0, 0, label(), Style::new()); }' }
  assert.deepEqual(said(imported), ['list.rs:1: "Working" is shown untranslated (set_string, page.rs:2)'])
  // Two enums may have a kind of one name.
  const kinds = (name) => rust(`enum Row { Note(String) }\nenum Step { Note(String) }\nfn rows() -> (Row, Step) { (Row::Note(tr("Offline")), Step::Note("Working".into())) }\nfn page(buf: &mut Buffer, one: ${name}) {\n    match one {\n        ${name}::Note(text) => buf.set_string(0, 0, text, Style::new()),\n    }\n}`)
  passes(kinds('Row'))
  assert.deepEqual(kinds('Step'), ['screen.rs:3: "Working" is shown untranslated (set_string, screen.rs:6)'])
  // So may two files a struct.
  const rows = (file) => said({
    'list.rs': 'pub struct Row { pub label: String }\nfn first() -> Row { Row { label: tr("Offline") } }',
    'other.rs': 'pub struct Row { pub label: String }\nfn first() -> Row { Row { label: "Working".into() } }',
    'page.rs': `use super::${file}::Row;\nfn page(buf: &mut Buffer, row: &Row) { buf.set_string(0, 0, row.label, Style::new()); }`,
  })
  passes(rows('list'))
  assert.deepEqual(rows('other'), ['other.rs:2: "Working" is shown untranslated (set_string, page.rs:2)'])
})

test('a name in the host means what its `use` line, its path or a module on the way leads to', () => {
  const tasks = (words) => `pub struct Task { pub title: String }\nimpl Task {\n    pub fn first() -> Self { Self { title: "${words}".into() } }\n}\npub const LAST: &str = "${words} last";\npub fn next() -> String { "${words} next".into() }`
  const shown = (use, text, type = 'Task') => said({
    'host/src/agent/task.rs': tasks('An agent'),
    'host/src/market/page.rs': `${use}\nfn tell(task: &${type}) { Words::Ours(&${text}); }`,
    'host/src/market/items/mod.rs': 'mod kept;\npub use kept::{LAST, Task, next as after};',
    'host/src/market/items/kept.rs': tasks('A row'),
    'host/crates/mail/src/lib.rs': tasks('A letter'),
  }).map((line) => /"(.*?)"/.exec(line)[1])
  assert.deepEqual(shown('use crate::agent::task::Task;', 'task.title'), ['An agent'])
  assert.deepEqual(shown('use super::items::{self, Task};', 'task.title'), ['A row'])
  assert.deepEqual(shown('use codync_mail::Task as Letter;', 'task.title', 'Letter'), ['A letter'])
  assert.deepEqual(shown('use crate::agent::task::*;', 'Task::first().title'), ['An agent'])
  assert.deepEqual(shown('', 'task.title', 'super::items::Task'), ['A row'])
  assert.deepEqual(shown('use crate::agent::task;', 'task::next()'), ['An agent next'])
  assert.deepEqual(shown('use crate::market::items::after;', 'after()'), ['A row next'])
  assert.deepEqual(shown('use super::items;', 'items::LAST'), ['A row last'])
  // Also in a pattern, and where one is made by its path.
  const unwrapped = (use) => said({
    'host/src/agent/task.rs': tasks('An agent'),
    'host/src/market/task.rs': tasks('A row'),
    'host/src/market/page.rs': `use crate::${use};\nfn mine() -> task::Task { task::Task { title: "A page".into() } }\nfn tell(task: Result<Task>) {\n    if let Ok(Task { title }) = task { Words::Ours(&title); }\n}`,
  }).map((line) => /"(.*?)"/.exec(line)[1])
  assert.deepEqual(unwrapped('agent::task::{self, Task}'), ['An agent', 'A page'])
  assert.deepEqual(unwrapped('{agent::task, market::task::Task}'), ['A row'])
  // One that comes from a library, or from nowhere the file says, is none of ours.
  passes(shown('use tokio::Task;', 'task.title'))
  passes(shown('', 'task.title'))
})

test('what is made for a trait belongs to its type, and to whatever has the trait', () => {
  const shown = (text, takes) => host(`trait Named { fn name(&self) -> String; }\nstruct Bot;\nimpl Named for Bot {\n    fn name(&self) -> String { "nothing here".into() }\n}\nstruct Room;\nimpl Named for Room {\n    fn name(&self) -> String { "nor here".into() }\n}\nfn tell(${takes}) { Words::Ours(&${text}); }`).map((line) => /"(.*?)"/.exec(line)[1])
  assert.deepEqual(shown('bot.name()', 'bot: &Bot'), ['nothing here'])
  assert.deepEqual(shown('one.name()', 'one: &dyn Named'), ['nothing here', 'nor here'])
})

test('of two Kotlin types of one name, a file means the one it imports or its own package has', () => {
  const engine = 'package com.codync.core\nclass Reconnect(val title: String)\nval engine = Reconnect("Offline")'
  const shown = (first) => said({
    'Engine.kt': engine,
    'Page.kt': 'package com.codync.app\nclass Reconnect(val title: String)\nval page = Reconnect(tr("Working"))',
    'Screen.kt': `package com.codync.app\n${first}\n@Composable fun Screen(of: Reconnect) { Text(of.title) }`,
  })
  passes(shown(''))
  assert.deepEqual(shown('import com.codync.core.Reconnect'), ['Engine.kt:3: "Offline" is shown untranslated (Text, Screen.kt:3)'])
})

test('the parts of a Swift tuple are followed by the names in its type', () => {
  const sheet = (shown) => swift(`struct Sheet: View {\n    @State private var result: (ok: Bool, text: String)?\n    let options: [(id: String, label: String)] = [("a", "Working"), (id: "b", label: "Offline")]\n    var body: some View { ${shown} }\n    func check() { result = (true, "Try again") }\n}`).map((line) => /"(.*?)"/.exec(line)?.[1])
  assert.deepEqual(sheet('if let result { Label(result.text, systemImage: result.ok ? "checkmark" : "xmark") }'), ['Try again'])
  assert.deepEqual(sheet('ForEach(options, id: \\.id) { option in Text(option.label) }'), ['Working', 'Offline'])
  passes(sheet('ForEach(options, id: \\.id) { option in Text(L10n.tr(option.label)).id(option.id) }'))
})

test('answers that lead back to each other are the same, whichever is asked for first', () => {
  const [line, describe, name] = ['line', 'describe', 'name']
  const calls = { line: [describe], describe: [line, name], name: [describe] }
  const asked = (...order) => {
    const answers = new Settled()
    const kept = { line: {}, describe: {}, name: {} }
    const ask = (one) => answers.of(kept[one], () => [...new Set([one, ...calls[one].flatMap(ask)])])
    return Object.fromEntries(order.map((one) => [one, ask(one).toSorted()]))
  }
  const all = [describe, line, name]
  for (const order of [[line, describe, name], [name, line, describe], [describe, name, line]]) assert.deepEqual(asked(...order), { line: all, describe: all, name: all })
})

test('the terminal shows a part of what a kind of an enum holds', () => {
  const dialog = (note) => rust(`enum Overlay {\n    Confirm(Box<Confirm>),\n    Help,\n}\nstruct Confirm { note: String }\nfn ask() -> Overlay { Overlay::Confirm(Box::new(Confirm { note: "esc try again".into() })) }\nfn page(buf: &mut Buffer, top: &Overlay) {\n    match top {\n        Overlay::Confirm(c) => buf.set_string(0, 0, ${note}, Style::new()),\n        Overlay::Help => {}\n    }\n}`)
  assert.deepEqual(dialog('&c.note'), ['screen.rs:6: "esc try again" is shown untranslated (set_string, screen.rs:9)'])
  assert.deepEqual(dialog('&tr(&c.note)'), ['screen.rs:6: "esc try again" is a line of keys: draw it with `keys`'])
  passes(dialog('&keys(&c.note)'))
})

test('what a failure says is told once in the terminal, where it is read', () => {
  const sheet = (text) => rust(`struct Sheet { error: Option<String> }\nfn page(buf: &mut Buffer, sheet: &Sheet) {\n    if let Some(error) = &sheet.error {\n        buf.set_string(0, 0, ${text}, Style::new());\n    }\n}`)
  assert.deepEqual(sheet('error').length, 1)
  passes(sheet('tr(error)'))
})

test('a reason the computer gives is translated with the sentence it fills in', () => {
  const shown = (text) => `class Box(val reason: String?)\n@Composable fun Screen(box: Box) { Text(${text}) }`
  assert.deepEqual(kotlin(shown('fill(tr("Not here: {reason}"), "reason" to box.reason)')), ['Screen.kt:2: what fills {reason} is shown untranslated (Text, Screen.kt:2)'])
  passes(kotlin(shown('tr(fill("Not here: {reason}", "reason" to box.reason))')))
  passes(kotlin(shown('fill(tr("Not here: {reason}"), "reason" to tr(box.reason))')))
  // Also where the sentence goes somewhere the check can't follow.
  assert.deepEqual(kotlin('class Box(val reason: String?)\nfun tell(box: Box) { post(fill(tr("Not here: {reason}"), "reason" to box.reason)) }'), ['Screen.kt:2: what fills {reason} is shown untranslated (fill, Screen.kt:2)'])
  // What stands in the place of a name is someone's.
  passes(kotlin('class Bot(val name: String)\n@Composable fun Screen(bot: Bot) { Text(fill(tr("Connect {host} first."), "host" to bot.name)) }'))
  assert.deepEqual(swift('struct Row: View {\n    let gap: String?\n    var body: some View { Text(L10n.fill(L10n.tr("Not here: {reason}"), ["reason": gap ?? ""])) }\n}'), ['Screen.swift:3: what fills {reason} is shown untranslated (Text, Screen.swift:3)'])
  assert.deepEqual(rust('fn page(why: &Value) -> String {\n    fill(&tr("Not here: {reason}"), &[("reason", why["reason"].as_str().unwrap_or_default())])\n}').length, 1)
  passes(rust('fn page(why: &Value) -> String {\n    tr(&fill("Not here: {reason}", &[("reason", why["reason"].as_str().unwrap_or_default())])).into_owned()\n}'))
})

test('what a value is called tells that the computer says it, also by the key it is read with', () => {
  const says = /what a failure or the computer says is shown untranslated/
  for (const name of ['reason', 'offReason', 'activity', 'loadWarning', 'fastModeIssue', 'screenUnavailable', 'installHint']) {
    assert.match(kotlin(`@Composable fun Screen(${name}: String?) { Text(${name}) }`).join(), says, name)
    passes(kotlin(`@Composable fun Screen(${name}: String?) { Text(tr(${name})) }`))
  }
  assert.match(kotlin('@Composable fun Screen(data: JsonObject) { Text(data.text("reason")) }').join(), says)
  assert.match(page('data["reason"].as_str().unwrap_or("")').join(), says)
  assert.match(page('data.get("reason").and_then(Value::as_str).unwrap_or("")').join(), says)
  passes(kotlin('@Composable fun Screen(data: JsonObject) { Text(data.text("name")) }'))
})

test('a status or kind the computer sends is shown by its phrase', () => {
  const run = (text) => `class Run(val status: String)\n@Composable fun Screen(run: Run) { Text(${text}) }`
  assert.deepEqual(kotlin(run('run.status')), ["Screen.kt:2: the computer's own word for a status or kind is shown untranslated (Text, Screen.kt:2)"])
  passes(kotlin(run('if (run.status == "done") tr("Working") else tr("Offline")')))
  assert.equal(swift('struct Row: View {\n    let step: Step\n    var body: some View { Text(step.kind) }\n}').length, 1)
  assert.equal(rust('fn page(buf: &mut Buffer, run: &Run) {\n    buf.set_string(0, 0, &run.status, Style::new());\n}').length, 1)
  // One of the screen's own is what it was given.
  passes(kotlin('@Composable fun Screen(open: Boolean) {\n    val state = tr(if (open) "Working" else "Offline")\n    Text(state)\n}'))
})

test('a view made with `.init` is given texts too', () => {
  const row = (label) => `struct Row: View {\n    let label: String\n    var body: some View { Text(label) }\n}\nstruct Screen: View {\n    var rows: [Row] { [.init(label: ${label})] }\n    var body: some View { ForEach(rows) { $0 } }\n}`
  assert.deepEqual(swift(row('"New bot"')), ['Screen.swift:6: "New bot" is shown untranslated (Text, Screen.swift:3)'])
  passes(swift(row('L10n.tr("New bot")')))
})

test('what the computer puts into a chat, a card or an answer is a phrase, since only the apps can translate it', () => {
  assert.deepEqual(host('fn card() -> Value {\n    json!({"title": "Nothing here", "id": "nothing here"})\n}'), ['card.rs:2: "Nothing here" is in no catalog'])
  assert.deepEqual(host('fn card(data: &mut Value) {\n    data["reason"] = "nothing at all".into();\n}'), ['card.rs:2: "nothing at all" is in no catalog'])
  passes(host('fn card(data: &mut Value) -> Value {\n    data["text"] = "Try again".into();\n    json!({"label": "New bot"})\n}'))
  // Where the words are written far from the card.
  assert.deepEqual(host('fn why(on: bool) -> &\'static str {\n    if on { "New bot" } else { "nothing at all" }\n}\nfn card(on: bool) -> Value { json!({"reason": why(on)}) }'), ['card.rs:2: "nothing at all" is in no catalog'])
  assert.deepEqual(host('const WHY: &str = "Nothing here.";\nfn card() -> Value { json!({"text": format!("{WHY} Try again.")}) }').map((line) => /"(.*?)"/.exec(line)[1]), ['Nothing here.', 'Nothing here. Try again.'])
  // A bot's own words are nobody's to translate, and a name is one in every language.
  passes(host('fn card(bot: &Bot) -> Value { json!({"text": bot.last_words(), "title": bot.name}) }'))
  assert.deepEqual(host('fn card(title: &str) -> Value { json!({"text": format!("Working · {title}")}) }'), ['card.rs:1: "Working · …" is in no catalog'], 'a title is no word of another phrase')
  passes(host('struct Kind { name: &\'static str }\nconst KINDS: [Kind; 1] = [Kind { name: "Nothing Here" }];\nfn card() -> Value { json!({"title": KINDS[0].name}) }'))
})

test('each line the computer writes is looked up by itself, until a phrase of several takes all that is left', () => {
  const text = (lines) => host(`fn card(words: &str) -> Value {\n    json!({"text": format!("${lines}")})\n}`)
  assert.deepEqual(text('Try again\\nNothing here\\nOffline'), ['card.rs:2: "Nothing here" is in no catalog'])
  passes(text('Try again\\nIts words:\\n{words}'))
  // What the code writes below someone's words is left as it is, so it can't say anything there.
  assert.equal(text('Its words:\\n{words}\\nNothing here').length, 1)
  assert.deepEqual(text('Nothing here\\nIts words:\\n{words}'), ['card.rs:2: "Nothing here" is in no catalog'])
  // On one line the phrase of several isn't what the apps find.
  assert.deepEqual(text('Its words: {words}'), ['card.rs:2: "Its words: …" is in no catalog'])
  assert.deepEqual(host('fn card() -> Value {\n    let mut lines = vec!["Nothing here".to_owned()];\n    lines.push("Try again".to_owned());\n    json!({"text": lines.join("\\n")})\n}'), ['card.rs:2: "Nothing here" is in no catalog'])
})

test('a notice, an alert and a failed step are for a person; what a bot says in an alert is not', () => {
  for (const call of ['self.notice("nothing at all", Style::Info)', 'notice(hub, bot, "nothing at all")', 'fail_step(db, run, "nothing at all")', 'self.note_fatal("nothing at all")', 'notify(hub, Words::Ours("nothing at all"))', 'notify(hub, Words::of("nothing at all", ours))']) {
    assert.deepEqual(host(`fn tell() { ${call}; }`), ['card.rs:1: "nothing at all" is in no catalog'], call)
  }
  passes(host('fn tell() { notify(hub, Words::Theirs("nothing at all")); }'))
  passes(host('fn tell() { self.notice("Try again", Style::Info); }'))
})

test('what an approval card asks is for a person, also in a file only agents read', () => {
  const tools = (text) => said({ 'host/src/demo/tools.rs': text })
  const missing = ['host/src/demo/tools.rs:1: "Save it: …" is in no catalog']
  assert.deepEqual(tools('fn save(name: &str) { let ask = Ask { kind, title: format!("Save it: {name}"), gate }; }'), missing)
  assert.deepEqual(tools('fn save(name: &str) { confirm(hub, bot, kind, payload, format!("Save it: {name}"), detail); }'), missing)
  passes(tools('fn save() { let ask = Ask { kind, title: "Try again".to_owned(), gate }; }'))
  passes(tools('fn save(name: &str) -> String { format!("Save it: {name}") }'))
})

test('Rust the parser once stopped at: an arm without a comma, `use<…>` of a type, an escape that is no character', () => {
  const after = '\nfn told() -> Value { json!({"text": "Nothing here."}) }'
  for (const code of ['fn f(x: E) { match x { E::A(y) => if y { b() } else { c() }\n E::B => {} } }', "trait T { fn a(&self) -> impl Iterator<Item = u8> + use<'_, Self>; }", 'const X: &str = "\\u{FFFFFF}";']) {
    assert.deepEqual(host(code + after).map((line) => /"(.*?)"/.exec(line)[1]), ['Nothing here.'], code)
  }
  assert.deepEqual(kotlin('Text("New bot\\u2026added")'), kotlin('Text("New bot…added")'), 'four digits, then letters')
})

test('an error a person can meet starts with a capital letter; one for whoever works on the code does not', () => {
  for (const code of ['bail!("Nothing here")', 'ensure!(on, "Nothing here")', 'return Err(problem("gone", anyhow!("Nothing here")))']) assert.deepEqual(host(`fn read(on: bool) -> Result<()> { ${code}; }`), ['card.rs:1: "Nothing here" is in no catalog'], code)
  assert.deepEqual(host('fn read() -> Result<()> { bail!("Couldn\'t read it: {error}") }'), ['card.rs:1: "Couldn\'t read it: …" is in no catalog'])
  assert.deepEqual(host('fn read() -> Result<()> { bail!("Left {name} out. {error}") }'), ['card.rs:1: "Left … out. …" is in no catalog'])
  passes(host('fn read(on: bool) -> Result<()> { ensure!(on, "nothing here"); bail!("Try again") }'))
  // A name at its start has its capital letter anyway.
  passes(host('fn read() -> Result<()> { bail!("Codex sent nothing") }'))
  passes(host('fn read() { tracing::warn!("Nothing here."); }'))
})

test("in Rust a reason holds for the whole function, list or statement below it", () => {
  const read = (above) => host(`${above}fn read() -> Result<()> {\n    if true { bail!("Nothing here") }\n    bail!("Nor here")\n}\nfn other() -> Result<()> { bail!("Not here") }`)
  assert.equal(read('').length, 3)
  assert.deepEqual(read('// interface-text-ok: only the agent reads it\n'), ['card.rs:6: "Not here" is in no catalog'])
  passes(host('// interface-text-ok: what the agent is told\nconst TOLD: [&str; 2] = [\n    "Nothing here.",\n    "Nor here.",\n];'))
  // Also for the pieces put into a sentence that has one.
  passes(host('fn told(on: bool) -> String {\n    let what = if on { "nothing here" } else { "all of it" };\n    // interface-text-ok: the agent reads it\n    let text = format!("It holds {what}.");\n    json!({"text": text}).to_string()\n}'))
  // On the phones one is for the text below it alone.
  assert.equal(kotlin('// interface-text-ok: a sample\n@Composable fun Screen() {\n    Text("New bot")\n}').length, 1)
})

test("what only agents or the terminal's commands read is left out, as the list of files says", () => {
  const code = 'fn read() -> Result<()> { bail!("Nothing here") }'
  for (const file of ['chat/tools.rs', 'chat/work_tools.rs', 'prompt/mod.rs', 'service/mod.rs', 'network_cli.rs']) passes(host(code, `host/src/${file}`))
  assert.equal(host(code, 'host/src/chat/cards.rs').length, 1)
})

test('what a screen helper shows on a Mac or answers whoever watches is a phrase, but not what only a bot reads', () => {
  const mac = (text, file = 'ViewingBadge.swift') => said({ [`apps/screen-macos/${file}`]: text }).map((line) => line.replace('apps/screen-macos/', ''))
  assert.deepEqual(mac('struct Badge: View { var body: some View { Text("New bot") } }'), ['ViewingBadge.swift:1: "New bot" is shown untranslated (Text, ViewingBadge.swift:1)'])
  passes(mac('struct Badge: View { var body: some View { Text(L10n.tr("New bot")) } }'))
  const refuse = (text) => `func read(_ on: Bool) throws { guard on else { throw HelperError("${text}") } }`
  assert.deepEqual(mac(refuse('Nothing here.'), 'Capture.swift'), ['Capture.swift:1: "Nothing here." is in no catalog'])
  passes(mac(refuse('nothing here'), 'Capture.swift'))
  passes(mac(refuse('Nothing here.'), 'Driver.swift'))
  assert.deepEqual(said({ 'apps/screen-linux/src/main.rs': 'fn read() -> Result<()> { bail!("Nothing here.") }' }), ['apps/screen-linux/src/main.rs:1: "Nothing here." is in no catalog'])
})

test('a sentence the cloud or a private relay answers with is a phrase; its SQL, its log and what an assistant reads are not', () => {
  const cloud = (text, file = 'cloud/src/routes/host.ts') => said({ [file]: text })
  assert.deepEqual(cloud('throw new ApiError("conflict", "Nothing here.");'), ['cloud/src/routes/host.ts:1: "Nothing here." is in no catalog'])
  assert.deepEqual(cloud("return jsonError(403, 'forbidden', 'Nothing here.')", 'private-relay/src/http.ts'), ['private-relay/src/http.ts:1: "Nothing here." is in no catalog'])
  assert.deepEqual(cloud('return `${name} is nothing here.`'), ['cloud/src/routes/host.ts:1: "… is nothing here." is in no catalog'])
  passes(cloud('throw new ApiError("gone", "Couldn\'t open the file.");\nthrow new ApiError("first", `Connect ${host} first.`);'))
  passes(cloud('// It says "Nothing here."\nthrow new ApiError("conflict", "nothing here");\nawait db.prepare("SELECT id FROM hosts WHERE name = ?").first();\nlog(`Clerk said: ${status}`);'))
  passes(cloud('const TOLD = "Nothing here.";', 'cloud/src/routes/assistant-tools.ts'))
})

test("a text of Android's own files is a string of a catalog's phrase", () => {
  passes(said({ 'res/values/strings.xml': '<resources>\n    <string name="offline">Couldn\\\'t open the file.</string>\n</resources>', 'AndroidManifest.xml': '<service android:label="@string/offline" android:name="Tile" />' }))
  assert.deepEqual(said({ 'res/values/strings.xml': '<resources>\n    <string name="offline">Nothing here</string>\n</resources>' }), ['res/values/strings.xml:2: "Nothing here" is in no catalog'])
  assert.deepEqual(said({ 'AndroidManifest.xml': '<service\n    android:label="New bot" />\n<receiver android:label="Codex" />' }), ['AndroidManifest.xml:2: "New bot" is shown untranslated (make it a <string> of res/values/strings.xml)'])
})

test('what iOS reads from the package by itself is a phrase, but not an intent that is never shown', () => {
  const intent = (title, more = '') => `import AppIntents\n\nstruct OpenIntent: AppIntent {\n    static let title: LocalizedStringResource = "${title}"\n${more}}`
  passes(swift(intent('New bot')))
  assert.deepEqual(swift(intent('Nothing here')), ['Screen.swift:4: "Nothing here" is in no catalog'])
  passes(swift(intent('Nothing here', '    static let isDiscoverable = false\n')))
  const asks = (text) => swift(intent('New bot', `    @Parameter(title: "Working", requestValueDialog: "${text}") var bot: Bot?\n`))
  passes(asks('Try again'))
  assert.deepEqual(asks('Which one?'), ['Screen.swift:5: "Which one?" is in no catalog'])
  // Its places stand in the catalogs as the package writes them, and what a name fills has nothing to translate.
  passes(swift(intent('New bot', '    static var parameterSummary: some ParameterSummary { Summary("Talk to \\(\\.$bot)") }\n')))
  assert.deepEqual(swift(intent('New bot', '    static let phrases = ["Call \\(.applicationName)"]\n')), ['Screen.swift:5: "Call ${applicationName}" is in no catalog'])
  passes(swift('import AppIntents\n\nstruct Bot: AppEntity {\n    var shown: DisplayRepresentation { DisplayRepresentation(title: "\\(name)") }\n}'))
  const asked = (reason) => said({ 'apps/project.yml': `targets:\n  iOS:\n    INFOPLIST_KEY_NSCameraUsageDescription: ${reason}` })
  passes(asked('Try again'))
  assert.deepEqual(asked('Take photos.'), ['apps/project.yml:3: "Take photos." is in no catalog'])
})

test("what the desktop's packages say is a phrase too: why macOS asks for a permission, and the Windows installer", () => {
  const asked = (reason) => said({ 'apps/desktop/electron-builder.yml': `mac:\n  extendInfo:\n    NSMicrophoneUsageDescription: ${reason}` })
  passes(asked('Try again'))
  assert.deepEqual(asked('Take photos.'), ['apps/desktop/electron-builder.yml:3: "Take photos." is in no catalog'])
  const installer = (box, text = 'New bot') => said({ 'installer.nsh': `LangString codyncOther 1033 "${text}"\n!macro customInstall\n  MessageBox MB_OK|MB_ICONQUESTION "${box}" /SD IDOK\n!macroend` })
  passes(installer('$(codyncOther)$\\n$\\nhttps://www.codync.dev/privacy$\\n$\\n$(codyncOther)'))
  assert.deepEqual(installer('$(codyncOther)', 'Nothing here.'), ['installer.nsh:1: "Nothing here." is in no catalog'])
  for (const box of ['New bot', '$(codyncOther)$\\nNew bot', '$(codyncOther) New bot$\\n$(codyncOther)']) {
    assert.deepEqual(installer(box), ['installer.nsh:3: "New bot" is shown untranslated (make it a LangString 1033 at the top of the file)'])
  }
})

test('a commit that touches no app and no catalog is not held up by either', () => {
  const app = { 'Screen.kt': '@Composable fun Screen() { Text("New bot") }' }
  passes(said(app, ['web/page.tsx']))
  assert.equal(said(app, [`${FOLDERS.kt}Screen.kt`]).length, 1)
  assert.equal(said(app, [CATALOG]).length, 1)
})
