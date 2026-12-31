// Checks tools/swiftlint/run.mjs with a stand-in for SwiftLint, in a repository of its own: node tools/swiftlint/run-test.mjs
// (what SwiftLint itself finds, each run of run.mjs checks: samples.swift).
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { globSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { afterEach, beforeEach, test } from 'node:test'
import { configured, ofApp, ofCommit } from './run.mjs'

// A git hook runs this with GIT_DIR and friends pointing at the real repository: cleared, or the scratch one isn't used.
for (const name of Object.keys(process.env)) if (name.startsWith('GIT_')) delete process.env[name]

const CONFIG = `# Comment
only_rules:
  - custom_rules
included:
  - App
  - Kit/Sources
custom_rules:
  no_menu:
    name: Menu
    regex: 'Menu'
    # A comment: with a colon
    message: "Use ours."

  no_list:
    regex: 'List'
`
const EVERY = 'no_menu no_list'
let root
const git = (...args) => execFileSync('git', ['-C', root, ...args], { encoding: 'utf8' })
const write = (file, text) => {
  mkdirSync(dirname(join(root, file)), { recursive: true })
  writeFileSync(join(root, file), text)
}
const stage = (file, text) => { write(file, text); git('add', file) }

/** Breaks a rule wherever a file names it, once a time; `seen` keeps the app's files of each run. */
let seen
const lint = async (folder) => {
  const app = join(folder, 'apps/ios')
  const { folders, rules } = configured(readFileSync(join(app, '.swiftlint.yml'), 'utf8'))
  const files = folders.flatMap((name) => globSync(join(app, name, '**/*.swift'))).sort()
  seen.push(files.map((file) => file.slice(app.length + 1)))
  return [...files, join(folder, 'tools/swiftlint/samples.swift')].flatMap((file) =>
    readFileSync(file, 'utf8').split(/\s+/).filter((word) => rules.includes(word)).map((rule_id) => ({ file, line: 1, character: 1, reason: 'Use ours.', rule_id })))
}
const broken = (found) => found.map(({ file, rule_id: rule }) => `${file}: ${rule}`)

beforeEach(() => {
  seen = []
  root = mkdtempSync(join(tmpdir(), 'swiftlint-test-'))
  git('init', '--quiet')
  stage('apps/ios/.swiftlint.yml', CONFIG)
  stage('tools/swiftlint/samples.swift', EVERY)
  for (const file of ['App/One.swift', 'App/Two.swift', 'Kit/Sources/Three.swift', 'Kit/Tests/Four.swift']) stage(`apps/ios/${file}`, 'fine')
  git('-c', 'user.name=t', '-c', 'user.email=t@invalid', 'commit', '--quiet', '-m', 'start')
})
afterEach(() => rmSync(root, { recursive: true, force: true }))

test('a config is read for its folders and rules', () => {
  assert.deepEqual(configured(CONFIG), { folders: ['App', 'Kit/Sources'], rules: ['no_menu', 'no_list'] })
  const real = configured(readFileSync(join(import.meta.dirname, '../../apps/ios/.swiftlint.yml'), 'utf8'))
  assert.ok(real.folders.includes('Kit/Sources') && real.rules.includes('bare_menu') && real.rules.includes('disable_without_reason'))
})

test("the whole app's mistakes come back, and the samples' don't", async () => {
  assert.deepEqual(await ofApp(root, lint), [])
  write('apps/ios/App/Two.swift', 'no_list')
  assert.deepEqual(broken(await ofApp(root, lint)), ['apps/ios/App/Two.swift: no_list'])
})

test('an answer that misses a rule counts for nothing', async () => {
  await assert.rejects(ofApp(root, async () => []), /applies none of our rules here/)
  await assert.rejects(ofApp(root, async (folder) => (await lint(folder)).filter(({ rule_id: rule }) => rule !== 'no_list')), /exactly once.* for no_list:/)
  write('tools/swiftlint/samples.swift', `${EVERY} no_menu`)
  await assert.rejects(ofApp(root, lint), /exactly once.* for no_menu:/)
})

test("a folder the app doesn't have any more is named", async () => {
  rmSync(join(root, 'apps/ios/App'), { recursive: true })
  await assert.rejects(ofApp(root, lint), /includes App, which apps\/ios doesn't have/)
})

test('a commit is checked as it is staged, its changed files alone', async () => {
  assert.deepEqual(await ofCommit(root, lint), [])
  assert.deepEqual(seen, [], 'nothing staged starts nothing')
  stage('apps/ios/App/One.swift', 'no_menu')
  write('apps/ios/App/One.swift', 'fixed on disk only')
  write('apps/ios/App/Two.swift', 'no_list on disk only')
  assert.deepEqual(broken(await ofCommit(root, lint)), ['apps/ios/App/One.swift: no_menu'])
  assert.deepEqual(seen, [['App/One.swift']])
})

test('a changed rule is held against the whole app, as it is staged', async () => {
  stage('apps/ios/.swiftlint.yml', `${CONFIG}  no_form:\n    regex: 'Form'\n`)
  await assert.rejects(ofCommit(root, lint), /exactly once.* for no_form:/, 'a rule comes with its sample')
  write('tools/swiftlint/samples.swift', `${EVERY} no_form`)
  await assert.rejects(ofCommit(root, lint), /exactly once.* for no_form:/, 'and the sample is in the commit too')
  git('add', 'tools/swiftlint/samples.swift')
  assert.deepEqual(await ofCommit(root, lint), [])
  assert.deepEqual(seen.at(-1), ['App/One.swift', 'App/Two.swift', 'Kit/Sources/Three.swift'])
})
