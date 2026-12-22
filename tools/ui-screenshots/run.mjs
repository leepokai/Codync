#!/usr/bin/env node
// Takes the pictures of a platform's screens before and after this checkout's change, and compares them
// (docs/guides/ui-screenshots.md):
//
//   node tools/ui-screenshots/run.mjs <desktop|android|ios> [--base <commit>] [--out <dir>]
//
// "After" is the checkout as it is, uncommitted changes included; "before" is its merge base with origin/dev, checked
// out beside it, unless --base names another commit. Both are drawn on this computer: pictures of two computers differ.
// A base's pictures are kept in the user's cache folder by what they were drawn from, so the next run needn't take
// them again. Prints the report's place; in GitHub Actions also the job's summary and the `different` output.
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { appendFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, renameSync, rmSync, statSync, utimesSync } from 'node:fs'
import { homedir, release, tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { parseArgs } from 'node:util'
import { compare } from './compare.mjs'
import { headline, markdown } from './report.mjs'

const root = resolve(import.meta.dirname, '../..')
const git = (...args) => execFileSync('git', ['-C', root, ...args], { encoding: 'utf8' }).trim()
const cache = join(process.env.XDG_CACHE_HOME ?? join(homedir(), process.platform === 'darwin' ? 'Library/Caches' : '.cache'), 'codync-ui-screenshots')
/** How many bases of a platform the cache keeps. */
const KEPT = 6

const platforms = { desktop: 'Desktop', android: 'Android', ios: 'iPhone' }
const { positionals: [platform], values } = parseArgs({ allowPositionals: true, options: { base: { type: 'string' }, out: { type: 'string' } } })
const title = platforms[platform]
if (!title) throw new Error('run.mjs needs a platform: desktop, android or ios')
const { sources, except = [], take, drawnBy = () => '' } = await import(`./${platform}.mjs`)
const out = resolve(values.out ?? join(import.meta.dirname, 'out', platform))
const base = git('rev-parse', '--verify', `${values.base ?? git('merge-base', 'HEAD', 'origin/dev')}^{commit}`)

/** The base's pictures: kept from an earlier run that drew the same files here, else drawn now. */
async function basePictures() {
  const files = git('ls-tree', '-r', base, '--', ...sources)
  const key = createHash('sha256').update(JSON.stringify([files, process.platform, release(), process.arch, drawnBy()])).digest('hex').slice(0, 24)
  const kept = join(cache, platform, key)
  if (existsSync(kept)) {
    utimesSync(kept, new Date(), new Date())
    return kept
  }
  mkdirSync(join(cache, platform), { recursive: true })
  const fresh = mkdtempSync(join(cache, platform, '.new-'))
  const tree = mkdtempSync(join(tmpdir(), 'ui-screenshots-'))
  git('worktree', 'add', '--quiet', '--detach', tree, base)
  try {
    await take(tree, fresh, root)
    renameSync(fresh, kept)
  } finally {
    rmSync(fresh, { recursive: true, force: true })
    git('worktree', 'remove', '--force', tree)
  }
  const all = readdirSync(join(cache, platform)).filter((name) => !name.startsWith('.')).map((name) => join(cache, platform, name))
  all.sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs).slice(KEPT).forEach((old) => rmSync(old, { recursive: true, force: true }))
  return kept
}

const paths = [...sources, ...except.map((path) => `:(exclude,glob)${path}`)]
if (!git('diff', '--name-only', base, '--', ...paths) && !git('ls-files', '--others', '--exclude-standard', '--', ...paths)) {
  console.log(`${title} screens: nothing changed that a picture can show`)
  process.exit()
}
const after = mkdtempSync(join(tmpdir(), 'ui-screenshots-'))
try {
  await take(root, after, root)
  const report = compare({ before: await basePictures(), after, out, title, commits: { before: base, after: git('rev-parse', 'HEAD') } })
  console.log(`${headline(report)}. ${join(out, 'report.html')}`)
  if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, markdown(report))
  if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, `different=${report.changed.length + report.added.length + report.removed.length > 0}\n`)
} finally {
  rmSync(after, { recursive: true, force: true })
}
