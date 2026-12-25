// The desktop's rule on interface text (interface-text.mjs). Each case is an app of a few lines, held only in memory, with
// what the rule says about it: phrases such as "Save" are the catalogs' own, "Made up" is in none.
import assert from 'node:assert/strict'
import { basename } from 'node:path'
import test from 'node:test'
import ts from 'typescript'
import { Texts } from './interface-text.mjs'

const options = { target: ts.ScriptTarget.ES2023, lib: ['lib.es2023.d.ts'], jsx: ts.JsxEmit.Preserve, module: ts.ModuleKind.ESNext, moduleResolution: ts.ModuleResolutionKind.Bundler, strict: true, noEmit: true, types: [] }
const disk = ts.createCompilerHost(options)
/** TypeScript's own types, read once. */
const library = new Map()
/** What every case may use: the translator, React's `useState` and what Electron shows. */
const GIVEN = `
declare namespace JSX { interface Element { is: 'element' } interface IntrinsicElements { [tag: string]: any } }
declare function tr(text: string): string
declare function fill(template: string, values: Record<string, string>): string
declare function useState<T>(first: T | (() => T)): [T, (next: T | ((last: T) => T)) => void]
declare function save(): Promise<void>
interface MenuItemConstructorOptions { label?: string; click?: () => void }
declare function popup(items: MenuItemConstructorOptions[]): void
`

/** What the rule says about an app of `files` (`{ 'View.tsx': text }`): `View.tsx:2: "Made up" is shown untranslated`. */
function said(files) {
  const app = new Map(Object.entries({ 'given.d.ts': GIVEN, ...files }).map(([name, text]) => [`/app/${name}`, text]))
  const host = {
    ...disk,
    directoryExists: undefined,
    fileExists: (name) => app.has(name) || disk.fileExists(name),
    readFile: (name) => app.get(name) ?? disk.readFile(name),
    getSourceFile(name, target) {
      if (app.has(name)) return ts.createSourceFile(name, app.get(name), target, true)
      if (!library.has(name)) library.set(name, disk.getSourceFile(name, target))
      return library.get(name)
    },
  }
  const program = ts.createProgram([...app.keys()], options, host)
  return [...new Texts(program).findings()].map(([node, message]) => {
    const file = node.getSourceFile()
    return `${basename(file.fileName)}:${file.getLineAndCharacterOfPosition(node.getStart(file)).line + 1}: ${message.replace(/: (?:give|add) it to .*$/, '')}`
  }).sort()
}
const view = (text) => said({ 'View.tsx': text })
const passes = (text) => assert.deepEqual(view(text), [])
const fails = (text, ...found) => assert.deepEqual(view(text), found)
const RAW = '"Made up" is shown untranslated'
const UNKNOWN = '"Made up" is in no catalog'

test('a text shown without the translator fails, in a page, an attribute and what a screen reader says', () => {
  fails('export const View = () => <p>Made up</p>', `View.tsx:1: ${RAW}`)
  fails("export const View = () => <>\n  <p title=\"Made up\" />\n  <img aria-label={'Made up'} />\n  {'Made up'}\n</>", ...[2, 3, 4].map((line) => `View.tsx:${line}: ${RAW}`))
  passes("export const View = () => <p title={tr('Save')} className=\"made up\" data-kind=\"made up\">{tr('Save')}</p>")
})

test('a text given to the translator has to be a phrase of the catalogs, with its places filled or not', () => {
  fails("export const View = () => <p>{tr('Made up')}</p>", `View.tsx:1: ${UNKNOWN}`)
  passes("export const View = ({ name }: { name: string }) => <p title={tr(`Delete ${name}?`)}>{fill(tr('Delete {name}?'), { name })}</p>")
  // Written in a `<code>`, a text is what to type.
  passes('export const View = () => <code>made up --now</code>')
})

test('a sentence is looked up with what fills it in', () => {
  fails("export const View = ({ on }: { on: boolean }) => <p>{tr('Save' + (on ? ' ✓' : ''))}</p>", 'View.tsx:1: "Save ✓" is in no catalog')
  fails("export const View = ({ name }: { name?: string }) => <p>{tr(`Delete ${name ?? 'Your computer'}?`)}</p>", 'View.tsx:1: "Delete Your computer?" is in no catalog')
  passes("export const View = ({ on }: { on: boolean }) => <p>{tr('Save') + (on ? ' ✓' : '')}</p>")
})

test('every text of a choice counts', () => {
  fails("export const View = ({ on }: { on: boolean }) => <p>{on ? 'Made up' : tr('Save')}</p>", `View.tsx:1: ${RAW}`)
  fails("export const View = ({ name }: { name?: string }) => <p>{name ?? 'Made up'}</p>", `View.tsx:1: ${RAW}`)
  fails("export const View = ({ on }: { on: boolean }) => <p>{on && 'Made up'}</p>", `View.tsx:1: ${RAW}`)
})

test("a choice between a text and its translation tells someone's words from the app's", () => {
  const list = (shown) => `const GROUPS = [{ title: 'Save', named: true }]\nexport const View = () => <>{GROUPS.map((one) => <p>{${shown}}</p>)}</>`
  passes(list('one.named ? one.title : tr(one.title)'))
  fails(list('one.title'), 'View.tsx:1: "Save" is shown untranslated (View.tsx:2)')
})

test('a component decides for its callers: one that translates what it is given takes phrases', () => {
  const shown = "const Row = ({ title }: { title: string }) => <p>{title}</p>\nexport const View = () => <Row title=\"Made up\" />"
  fails(shown, `View.tsx:2: ${RAW}`)
  passes(shown.replace('{title}</p>', '{tr(title)}</p>').replace('Made up', 'Save'))
  fails(shown.replace('{title}</p>', '{tr(title)}</p>'), `View.tsx:2: ${UNKNOWN}`)
  // However it takes its props: the rest of them, all of them, or by way of another component.
  fails("const Row = ({ id, ...rest }: { id: string; title: string }) => <p id={id} {...rest} />\nexport const View = () => <Row id=\"made up\" title=\"Made up\" />", `View.tsx:2: ${RAW}`)
  fails("const Row = (props: { title: string }) => <p>{props.title}</p>\nexport const View = () => <Row title=\"Made up\" />", `View.tsx:2: ${RAW}`)
  fails("const Text = ({ children }: { children: string }) => <p>{children}</p>\nconst Row = ({ title }: { title: string }) => <Text>{title}</Text>\nexport const View = () => <Row title=\"Made up\" />", `View.tsx:3: ${RAW}`)
})

test('a function that gives what it takes to the translator takes phrases', () => {
  fails("const named = (text: string) => fill(tr(text), {})\nexport const View = () => <p>{named('Save')}{named('Made up')}</p>", `View.tsx:2: ${UNKNOWN}`)
})

test('a text stays the text through a function that gives it back in another form', () => {
  const row = (shown) => `function first(text: string): string {\n  return ${shown}.split('\\n').find(Boolean) ?? ''\n}\nexport const View = ({ last }: { last?: string }) => <p>{first(last ?? 'Made up')}</p>`
  fails(row('text'), `View.tsx:4: ${RAW}`)
  fails(row('tr(text)'), `View.tsx:4: ${UNKNOWN}`)
  passes(row('text').replace("'Made up'", "tr('Save')"))
})

test('a text is told in the file that writes it, with the place that shows it', () => {
  assert.deepEqual(said({
    'labels.ts': "export const TITLE = 'Made up'\nexport const title = (on: boolean) => {\n  if (on) return 'Made up too'\n  return TITLE\n}\n",
    'View.tsx': "import { title } from './labels'\nexport const View = () => <p>{title(true)}</p>",
  }), ['labels.ts:1: "Made up" is shown untranslated (View.tsx:2)', 'labels.ts:3: "Made up too" is shown untranslated (View.tsx:2)'])
})

test('what a state, a class, a map and a ref are set to counts', () => {
  fails("export const View = () => {\n  const [note, setNote] = useState('Save')\n  setNote('Made up')\n  return <p>{tr(note)}</p>\n}", `View.tsx:3: ${UNKNOWN} (View.tsx:4)`)
  fails("class Store {\n  note = ''\n  fail() { this.note = 'Made up' }\n}\nexport const View = ({ store }: { store: Store }) => <p>{store.note}</p>", `View.tsx:3: ${RAW} (View.tsx:5)`)
  fails("class Store {\n  readonly refused = new Map<string, string>()\n  refuse(id: string) { this.refused.set(id, 'Made up') }\n}\nexport const View = ({ store }: { store: Store }) => <p>{store.refused.get('a')}</p>", `View.tsx:3: ${RAW} (View.tsx:5)`)
})

test('what a failure says is told where it is shown, however it got there', () => {
  const FAILURE = 'What a failure or the computer says is shown untranslated'
  fails("export const View = ({ error }: { error: string | null }) => <p>{error}</p>", `View.tsx:1: ${FAILURE}`)
  fails("export const View = () => {\n  const [problem, setProblem] = useState<string | null>(null)\n  save().catch((cause: Error) => setProblem(cause.message))\n  return <p>{problem}</p>\n}", `View.tsx:4: ${FAILURE}`)
  fails("const failed = new Map<string, string>()\nsave().catch((cause: Error) => failed.set('a', cause.message))\nexport const View = () => <p>{failed.get('a')}</p>", `View.tsx:3: ${FAILURE}`)
  const result = (text) => `export const View = () => {\n  const [result, setResult] = useState<{ ok: boolean; text: string } | null>(null)\n  save().catch((cause: Error) => setResult({ ok: false, text: ${text} }))\n  return <p>{result?.text}</p>\n}`
  fails(result('cause.message'), `View.tsx:4: ${FAILURE}`)
  passes(result('tr(cause.message)'))
  passes("export const View = ({ error }: { error: string | null }) => <p hidden={!error}>{tr(error ?? '')}</p>")
  // A switch of that name says nothing.
  passes('export const View = ({ error }: { error: boolean }) => <p>{error}</p>')
})

test('a reason the computer gives is translated with the sentence it fills in', () => {
  const row = (shown) => `export const View = ({ box }: { box: { reason?: string; name: string } }) => {\n  const reason = box.reason ?? ''\n  return <p>{${shown}}</p>\n}`
  const RAW_REASON = 'What fills {reason} is shown untranslated'
  fails(row("fill(tr('Not available here: {reason}'), { reason: box.reason ?? '' })"), `View.tsx:3: ${RAW_REASON}`)
  fails(row("fill(tr('Not available here: {reason}'), { reason })"), `View.tsx:3: ${RAW_REASON}`)
  passes(row("tr(fill('Not available here: {reason}', { reason }))"))
  passes(row("fill(tr('Not available here: {reason}'), { reason: tr(reason) })"))
  passes(row("fill(tr('Delete {name}?'), { name: box.name })"))
  // What is translated by the time it gets its name is no message any more.
  passes("export const View = ({ box }: { box: { reason?: string } }) => {\n  const reason = box.reason ? tr(box.reason) : ''\n  return <p>{reason}</p>\n}")
})

test('what a value is called tells that the computer says it, in a list too', () => {
  const MESSAGE = 'What a failure or the computer says is shown untranslated'
  for (const name of ['reason', 'activity', 'saveWarning', 'fastModeIssue', 'installHint']) {
    fails(`export const View = ({ ${name} }: { ${name}?: string }) => <p>{${name}}</p>`, `View.tsx:1: ${MESSAGE}`)
    passes(`export const View = ({ ${name} }: { ${name}?: string }) => <p>{tr(${name} ?? '')}</p>`)
  }
  fails('export const View = ({ gaps }: { gaps: string[] }) => <>{gaps.map((gap) => <p>{gap}</p>)}</>', `View.tsx:1: ${MESSAGE}`)
  fails('export const View = ({ reason }: { reason: string | null }) => <p>{String(reason)}</p>', `View.tsx:1: ${MESSAGE}`)
  passes('export const View = ({ gaps }: { gaps: string[] }) => <>{gaps.map((gap) => <p>{tr(gap)}</p>)}</>')
})

test('a status or kind the computer sends is shown by its phrase', () => {
  const run = (shown) => `export const View = ({ run }: { run: { status: string } }) => {\n  const status = run.status === 'done' ? tr('Done') : tr('Save')\n  return <p>{${shown}}</p>\n}`
  fails(run('run.status'), "View.tsx:3: The computer's own word for a status or kind is shown untranslated")
  passes(run('status'))
})

test('a list keeps its texts through a spread, `String()` and a function each is handed to', () => {
  fails("const FIRST = ['Made up']\nexport const View = () => <>{[...FIRST, tr('Save')].map((line) => <p>{line}</p>)}</>", `View.tsx:1: ${RAW} (View.tsx:2)`)
  fails("export const View = () => <p>{String('Made up')}</p>", `View.tsx:1: ${RAW}`)
})

test('what the fields of an object say is followed to where they are shown, but a name is not', () => {
  const list = (items) => `interface Item { id: string; name?: string; label?: string }\n${items}\nconst List = ({ items }: { items: Item[] }) => <>{items.map((one) => <p>{one.name}{one.label}</p>)}</>\nexport const View = () => <List items={ITEMS} />`
  fails(list("const ITEMS: Item[] = [{ id: 'made up', label: 'Made up' }]"), `View.tsx:2: ${RAW} (View.tsx:3)`)
  fails(list("const ITEMS = [{ id: 'made up', label: 'Made up' }]"), `View.tsx:2: ${RAW} (View.tsx:3)`)
  fails(list("const ITEMS = ['a', 'b'].map((id) => ({ id, label: 'Made up' }))"), `View.tsx:2: ${RAW} (View.tsx:3)`)
  passes(list("const ITEMS: Item[] = [{ id: 'made up', name: 'Made up' }]"))
})

test('what a pattern takes out of a list or an object counts', () => {
  fails("const PAIRS = { on: ['play', 'Made up'], off: ['stop', 'Save'] } as const\nexport const View = ({ is }: { is: 'on' | 'off' }) => {\n  const [icon, label] = PAIRS[is]\n  return <p className={icon}>{tr(label)}</p>\n}", `View.tsx:1: ${UNKNOWN} (View.tsx:4)`)
  fails("const LABELS = { on: { icon: 'play', label: 'Made up' }, off: { icon: 'stop', label: 'Made up' } }\nexport const View = ({ is }: { is: 'on' }) => {\n  const { icon, label } = LABELS[is]\n  return <p className={icon}>{label}</p>\n}", `View.tsx:1: ${RAW} (View.tsx:4)`)
})

test('a word made of an id with a capital is a text', () => {
  fails("export const View = ({ size }: { size: 'small' | 'made' }) => <p>{size[0]!.toUpperCase() + size.slice(1)}</p>", 'View.tsx:1: "Small" is shown untranslated')
  fails("export const View = ({ id }: { id: string }) => <p>{id.charAt(0).toUpperCase() + id.slice(1)}</p>", 'View.tsx:1: An id with a capital is shown untranslated')
  passes("export const View = ({ id }: { id: string }) => <p>{tr(id[0].toUpperCase() + id.slice(1))}</p>")
})

test('a sentence with its period is a phrase wherever it is written; a line for a log has none', () => {
  fails("export const refuse = () => { throw new Error('This is made up.') }", 'View.tsx:1: "This is made up." is in no catalog')
  fails("export const refuse = (cause: string) => { throw new Error(`Couldn't make it up: ${cause}`) }", `View.tsx:1: "Couldn't make it up: …" is in no catalog`)
  passes("export const refuse = () => { throw new Error('This is made up') }")
})

test("what Electron shows is a text, and a test's or the demo's is not", () => {
  fails("export const open = () => popup([{ label: 'Made up' }])", `View.tsx:1: ${RAW}`)
  assert.deepEqual(said({ 'View.test.tsx': 'export const View = () => <p>Made up</p>', 'demo/View.tsx': 'export const View = () => <p>Made up</p>' }), [])
})
