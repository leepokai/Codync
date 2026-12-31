#!/usr/bin/env node
// Takes the pictures of a platform's screens before and after this checkout's change, and compares them
// (docs/guides/ui-screenshots.md):
//
//   node tools/ui-screenshots/run.mjs <desktop|android|ios> [--base <commit>]
//
// "After" is the checkout as it is, uncommitted changes included; "before" is its merge base with origin/dev, checked
// out beside it, unless --base names another commit. Both are drawn on this computer: pictures of two computers differ.
// A commit's pictures are kept in the user's cache folder by what they were drawn from, so the next run needn't take
// them again. Prints how many screens changed and where the report is.
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { existsSync, mkdirSync, mkdtempSync, readdirSync, renameSync, rmSync, statSync, utimesSync } from 'node:fs'
import { homedir, release, tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { parseArgs } from 'node:util'
import { interruptible } from './command.mjs'
import { compare, page } from './compare.mjs'
import { headline, platforms } from './report.mjs'

const root = resolve(import.meta.dirname, '../..')
/** Of how many commits the cache keeps a platform's pictures. */
const KEPT = 12
/** Git's own empty tree. */
const NOTHING = '4b825dc642cb6eb9a060e54bf8d69288fbee4904'

const { positionals: [platform], values } = parseArgs({ allowPositionals: true, options: { base: { type: 'string' } } })
if (!Object.hasOwn(platforms, platform)) throw new Error('run.mjs needs a platform: desktop, android or ios')
const app = await import(`./${platform}.mjs`)
const { drawnBy = () => '', sources, except = [] } = app
const git = (...args) => execFileSync('git', ['-C', root, ...args], { encoding: 'utf8', maxBuffer: 1 << 26 }).trim()
/** The files the platform's pictures can show: its `sources`, but for `except`. */
const files = ['--', ...sources, ...except.map((path) => `:(exclude,glob)${path}`)]
/** Whether the checkout, uncommitted and new files included, differs from `commit` in one of them. */
const touched = (commit) => Boolean(git('diff', '--name-only', commit, ...files) || git('ls-files', '--others', '--exclude-standard', ...files))
const out = join(import.meta.dirname, 'out', platform)
const cache = join(process.env.XDG_CACHE_HOME ?? join(homedir(), process.platform === 'darwin' ? 'Library/Caches' : '.cache'), 'codync-ui-screenshots', platform)
const base = git('rev-parse', '--verify', `${values.base ?? git('merge-base', 'HEAD', 'origin/dev')}^{commit}`)

async function take(tree, out) {
  signal.throwIfAborted()
  await app.take(tree, out, root, { signal })
  signal.throwIfAborted()
}

/** Where a commit's pictures are kept: by the content they are drawn from, and by what draws them here. */
const place = (commit) => join(cache, createHash('sha256').update(JSON.stringify([git('diff-tree', '-r', NOTHING, commit, ...files), process.platform, release(), process.arch, drawnBy(root)])).digest('hex').slice(0, 24))

/** The pictures kept in `kept` by an earlier run, or else drawn by `draw` into `fresh`, a folder of this run's, and kept. */
async function pictures(kept, fresh, draw) {
  if (existsSync(kept)) {
    utimesSync(kept, new Date(), new Date())
    return kept
  }
  await draw(fresh)
  try {
    renameSync(fresh, kept)
  } catch (error) {
    // Another worktree's run drew the same meanwhile: its pictures are these.
    if (!existsSync(kept)) throw error
  }
  const all = readdirSync(cache).filter((name) => !name.startsWith('.')).map((name) => join(cache, name))
  all.sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs).slice(KEPT).forEach((old) => rmSync(old, { recursive: true, force: true }))
  return kept
}

/**
 * The base's pictures. A base whose suite fails must not hold the change that repairs it, so what it did draw is
 * compared and the report says so.
 */
async function basePictures(fresh) {
  const draw = async (out) => {
    const tree = mkdtempSync(join(tmpdir(), 'ui-screenshots-'))
    // No hooks: this repository's post-checkout one fills a worktree with a copy of the host's build.
    git('-c', 'core.hooksPath=/dev/null', 'worktree', 'add', '--quiet', '--detach', tree, base)
    try {
      await take(tree, out)
    } finally {
      git('worktree', 'remove', '--force', tree)
    }
  }
  try {
    return { before: await pictures(place(base), fresh, draw) }
  } catch (error) {
    signal.throwIfAborted()
    console.error(`The base (${base}) could not be drawn whole:`, error)
    return { before: fresh, note: 'The base could not be drawn whole: a screen it lacks counts as new.' }
  }
}

// The last run's report says nothing about this one, which may end without drawing.
rmSync(out, { recursive: true, force: true })
if (!touched(base)) {
  console.log(`${platforms[platform]} screens: nothing changed that a picture can show`)
  process.exit()
}
mkdirSync(cache, { recursive: true })
// One signal stops both draws. The platform unwinds first, then the base checkout and the cache directories.
const signal = interruptible()
const temporary = ['.after-', '.before-'].map((side) => mkdtempSync(join(cache, side)))
try {
  // Uncommitted changes are of no commit: their pictures aren't kept.
  const uncommitted = touched('HEAD')
  const after = uncommitted ? temporary[0] : await pictures(place('HEAD'), temporary[0], (out) => take(root, out))
  if (uncommitted) await take(root, after)
  const commits = { before: base, after: git('rev-parse', 'HEAD') }
  const report = compare({ ...(await basePictures(temporary[1])), after, out, platform, commits })
  console.log(`${headline(report)}. ${page(out, platform)}`)
} catch (error) {
  if (!signal.aborted) throw error
} finally {
  for (const dir of temporary) rmSync(dir, { recursive: true, force: true })
}
