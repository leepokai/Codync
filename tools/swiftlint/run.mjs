#!/usr/bin/env node
// The iPhone app's UI rules (apps/ios/.swiftlint.yml), checked by the one SwiftLint pins.json names: here before each
// commit, on Linux for every pull request (ios-lint.yml), and on a Mac with the iOS Kit (kit.yml)
// (docs/guides/clean-code/lint-rules.md#the-iphones-ui-rules).
//
//   node tools/swiftlint/run.mjs            the whole app
//   node tools/swiftlint/run.mjs --staged   what a commit changes, as it is staged (.githooks/pre-commit)
//   node tools/swiftlint/run.mjs --install  nothing yet: only downloads SwiftLint where it is missing, a step of its
//                                           own in CI, whose failure tools/pr-gate.py takes for a failed download
//
// Exits 1 when the code breaks a rule and 2 when it couldn't be checked. On its own SwiftLint passes in silence where it
// finds no SourceKit, and without a rule whose regex it can't read. So samples.swift, which breaks every rule, is
// checked along with the app, and an answer that misses one of them counts for nothing.
import { execFile, execFileSync } from 'node:child_process'
import { existsSync, mkdtempSync, readFileSync, realpathSync, rmSync } from 'node:fs'
import { homedir, tmpdir } from 'node:os'
import { join, relative } from 'node:path'
import { fileURLToPath } from 'node:url'
import { promisify } from 'node:util'
import { pinnedTool } from '../pinned-tool.mjs'

const ROOT = join(import.meta.dirname, '../..')
const APP = 'apps/ios'
const CONFIG = `${APP}/.swiftlint.yml`
const OURS = 'tools/swiftlint'
const SAMPLES = `${OURS}/samples.swift`
/** The version, the checksum of its Mac archive and the digest of its Linux image. */
const pins = JSON.parse(readFileSync(join(import.meta.dirname, 'pins.json'), 'utf8'))
const run = promisify(execFile)

/** SwiftLint doesn't run on this computer, which says nothing about the code. */
class Unavailable extends Error {}

/** The folders the config in `root` checks, and its rules' names. */
export function configured(root) {
  const text = readFileSync(join(root, CONFIG), 'utf8')
  const under = (key) => new RegExp(`^${key}:\\n((?:(?:[ #].*)?\\n)*)`, 'm').exec(text)?.[1] ?? ''
  return {
    folders: [...under('included').matchAll(/^ {2}- (\S+)$/gm)].map((m) => m[1]),
    rules: [...under('custom_rules').matchAll(/^ {2}(\w+):$/gm)].map((m) => m[1]),
  }
}

/**
 * What runs the pinned SwiftLint on the files in `root`, before its own arguments. Linux gets its image: the release's
 * Linux program needs system libraries and a SourceKit of its own choice, which a runner's next image may not have, and
 * the one it needs neither for (`swiftlint-static`) skips every rule we have.
 */
async function program(root) {
  if (process.platform === 'linux') {
    return ['docker', 'run', '--rm', '--network', 'none', '--volume', `${root}:${root}:ro`, '--workdir', join(root, APP),
      `ghcr.io/realm/swiftlint:${pins.version}@sha256:${pins.linux}`]
  }
  if (process.platform !== 'darwin') throw new Unavailable(`SwiftLint has no program for ${process.platform}`)
  const url = `https://github.com/realm/SwiftLint/releases/download/${pins.version}/portable_swiftlint.zip`
  const cache = join(homedir(), '.cache/codync-swiftlint')
  return [await pinnedTool({ name: 'SwiftLint', size: '12 MB', cache, version: pins.version, url, checksum: pins.mac, bin: 'swiftlint' })
    .catch((error) => { throw new Unavailable(error.message) })]
}

/** The pinned SwiftLint, called with its arguments on the files in `root`; downloaded first where it is missing. */
async function installed(root) {
  const [command, ...before] = await program(root)
  const call = (...args) => run(command, [...before, ...args], { cwd: join(root, APP), maxBuffer: 64 * 1024 * 1024 })
    // 2 is a rule broken, which the samples always do.
    .catch((error) => { if (error.code === 2) return error; throw new Unavailable(error.stderr?.trim() || error.message) })
  const version = (await call('version')).stdout.trim()
  if (version !== pins.version) throw new Error(`${OURS}/pins.json names SwiftLint ${pins.version}, but what it pins for ${process.platform} is ${version}.`)
  return call
}

/** What SwiftLint finds in the app and the samples in `root`. */
async function swiftlint(root) {
  const call = await installed(root)
  // For a folder it goes by the config's `included`, a file it takes as it is.
  return JSON.parse((await call('lint', '--strict', '--quiet', '--no-cache', '--reporter', 'json', '.', join(root, SAMPLES))).stdout)
}

/** What `lint` (SwiftLint) finds in the app in `root`, once it found every rule broken in the samples. */
async function findings(root, lint) {
  const { rules } = configured(root)
  // By their real paths: a Mac's temporary folder has two names.
  const found = (await lint(root)).map(({ file, ...rest }) => ({ ...rest, file: relative(realpathSync(root), realpathSync(file)) }))
  const samples = found.filter(({ file }) => file === SAMPLES).map(({ rule_id: rule }) => rule)
  if (!samples.length) throw new Unavailable('SwiftLint applies none of our rules here, as when it finds no SourceKit')
  const wrong = rules.filter((rule) => samples.filter((other) => other === rule).length !== 1)
  if (wrong.length) throw new Error(`${SAMPLES} must break each rule of ${CONFIG} exactly once, and SwiftLint finds it otherwise for ${wrong.join(', ')}: fix the rule (one with \`included\` must name samples.swift there too) or its sample.`)
  return found.filter(({ file }) => file !== SAMPLES)
}

/** What the whole app in `root` breaks. */
export async function ofApp(root = ROOT, lint = swiftlint) {
  const { folders } = configured(root)
  const gone = folders.filter((folder) => !existsSync(join(root, APP, folder)))
  // SwiftLint says nothing of a folder that isn't there.
  if (gone.length) throw new Error(`${CONFIG} includes ${gone.join(', ')}, which ${APP} doesn't have: name the folder that took its place.`)
  return findings(root, lint)
}

/** What the commit being made in `root` breaks: its files as they are staged, whatever else is in the working copy. */
export async function ofCommit(root = ROOT, lint = swiftlint) {
  const git = (args, input) => execFileSync('git', ['-C', root, ...args], { encoding: 'utf8', input })
  const changed = git(['diff', '--cached', '--name-only', '--diff-filter=d', '-z', '--', `${APP}/*.swift`, CONFIG, OURS]).split('\0').filter(Boolean)
  if (!changed.length) return []
  // Another rule or another SwiftLint may speak about any file.
  const all = changed.some((file) => !file.endsWith('.swift') || file === SAMPLES)
  const staged = mkdtempSync(join(tmpdir(), 'swiftlint-'))
  try {
    git(['checkout-index', `--prefix=${staged}/`, '-z', '--stdin'], git(['ls-files', '-z', '--', CONFIG, SAMPLES, ...(all ? [`${APP}/*.swift`] : changed)]))
    return await findings(staged, lint)
  } finally {
    rmSync(staged, { recursive: true, force: true })
  }
}

async function main() {
  const staged = process.argv.includes('--staged')
  try {
    // Before a commit it is a Mac's: an image of 250 MB is too much to wait for there.
    if (staged && process.platform !== 'darwin') throw new Unavailable('only a Mac runs SwiftLint before a commit')
    if (process.argv.includes('--install')) {
      await installed(ROOT)
      return
    }
    const broken = await (staged ? ofCommit() : ofApp())
    for (const { file, line, character, reason, rule_id: rule } of broken) console.log(`${file}:${line}:${character}: ${reason} (${rule})`)
    process.exitCode = broken.length ? 1 : 0
  } catch (error) {
    const skipped = staged && error instanceof Unavailable
    console.error(skipped ? `pre-commit: the iPhone's UI rules were skipped (${error.message}); CI's iOS lint still checks them.` : error.message)
    process.exitCode = skipped ? 0 : 2
  }
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) await main()
