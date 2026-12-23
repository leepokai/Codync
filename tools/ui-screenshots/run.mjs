#!/usr/bin/env node
// Takes the pictures of a platform's screens before and after this checkout's change, and compares them
// (docs/guides/ui-screenshots.md):
//
//   node tools/ui-screenshots/run.mjs <desktop|android|ios> [--base <commit>]
//
// "After" is the checkout as it is, uncommitted changes included; "before" is its merge base with origin/dev, checked
// out beside it, unless --base names another commit. Both are drawn on this computer: pictures of two computers differ.
// A base's pictures are kept in the user's cache folder by what they were drawn from, so the next run needn't take
// them again. Prints the report's place; in GitHub Actions also the job's summary and the output `report` (its JSON).
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { appendFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, renameSync, rmSync, statSync, utimesSync } from 'node:fs'
import { homedir, release, tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { parseArgs } from 'node:util'
import { compare, page } from './compare.mjs'
import { headline, markdown, platforms } from './report.mjs'

const root = resolve(import.meta.dirname, '../..')
const git = (...args) => execFileSync('git', ['-C', root, ...args], { encoding: 'utf8' }).trim()
/** How many bases of a platform the cache keeps. */
const KEPT = 6

const { positionals: [platform], values } = parseArgs({ allowPositionals: true, options: { base: { type: 'string' } } })
if (!Object.hasOwn(platforms, platform)) throw new Error('run.mjs needs a platform: desktop, android or ios')
const { sources, except = [], take, drawnBy = () => '' } = await import(`./${platform}.mjs`)
const out = join(import.meta.dirname, 'out', platform)
const cache = join(process.env.XDG_CACHE_HOME ?? join(homedir(), process.platform === 'darwin' ? 'Library/Caches' : '.cache'), 'codync-ui-screenshots', platform)
const base = git('rev-parse', '--verify', `${values.base ?? git('merge-base', 'HEAD', 'origin/dev')}^{commit}`)

/**
 * The base's pictures: kept from an earlier run that drew the same files here, else drawn now. A base whose suite fails
 * must not hold the change that repairs it, so what it did draw is compared and the report says so.
 */
async function basePictures(fresh) {
  const files = git('ls-tree', '-r', base, '--', ...sources)
  const key = createHash('sha256').update(JSON.stringify([files, process.platform, release(), process.arch, drawnBy(root)])).digest('hex').slice(0, 24)
  const kept = join(cache, key)
  if (existsSync(kept)) {
    utimesSync(kept, new Date(), new Date())
    return { before: kept }
  }
  const tree = mkdtempSync(join(tmpdir(), 'ui-screenshots-'))
  // No hooks: this repository's post-checkout one fills a worktree with a copy of the host's build.
  git('-c', 'core.hooksPath=/dev/null', 'worktree', 'add', '--quiet', '--detach', tree, base)
  try {
    await take(tree, fresh, root)
  } catch (error) {
    console.error(`The base (${base}) could not be drawn whole:`, error)
    return { before: fresh, note: 'The base could not be drawn whole: a screen it lacks counts as new.' }
  } finally {
    git('worktree', 'remove', '--force', tree)
  }
  try {
    renameSync(fresh, kept)
  } catch (error) {
    // Another worktree's run drew the same base meanwhile: its pictures are these.
    if (!existsSync(kept)) throw error
  }
  const all = readdirSync(cache).filter((name) => !name.startsWith('.')).map((name) => join(cache, name))
  all.sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs).slice(KEPT).forEach((old) => rmSync(old, { recursive: true, force: true }))
  return { before: kept }
}

// The last run's report says nothing about this one, which may end without drawing.
rmSync(out, { recursive: true, force: true })
const paths = [...sources, ...except.map((path) => `:(exclude,glob)${path}`)]
if (!git('diff', '--name-only', base, '--', ...paths) && !git('ls-files', '--others', '--exclude-standard', '--', ...paths)) {
  console.log(`${platforms[platform]} screens: nothing changed that a picture can show`)
  process.exit()
}
mkdirSync(cache, { recursive: true })
const [after, fresh] = ['.after-', '.before-'].map((side) => mkdtempSync(join(cache, side)))
try {
  await take(root, after, root)
  const report = compare({ ...(await basePictures(fresh)), after, out, platform, commits: { before: base, after: git('rev-parse', 'HEAD') } })
  console.log(`${headline(report)}. ${page(out, platform)}`)
  if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, markdown(report))
  if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, `report=${JSON.stringify(report)}\n`)
} finally {
  for (const dir of [after, fresh]) rmSync(dir, { recursive: true, force: true })
}
