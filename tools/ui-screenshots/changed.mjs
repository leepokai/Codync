#!/usr/bin/env node
// Which platforms' pictures a change can alter, by the files it touches: run.mjs draws nothing for the others, and CI
// (.github/workflows/ui-screenshots.yml) starts no job for them. Prints them and, in GitHub Actions, sets the output
// `platforms`, a JSON list, and with --head an output for each of them: what that commit's pictures are drawn from.
//
//   node tools/ui-screenshots/changed.mjs --base <commit> [--head <commit>]
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { appendFileSync, realpathSync } from 'node:fs'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'
import { platforms } from './report.mjs'

const root = resolve(import.meta.dirname, '../..')
/** Git's own empty tree. */
const NOTHING = '4b825dc642cb6eb9a060e54bf8d69288fbee4904'

export const git = (...args) => execFileSync('git', ['-C', root, ...args], { encoding: 'utf8', maxBuffer: 1 << 26 }).trim()
/** The files a platform's pictures can show: `sources`, and `except` what in there can't, both of its module (desktop.mjs). */
const files = ({ sources, except = [] }) => ['--', ...sources, ...except.map((path) => `:(exclude,glob)${path}`)]

/** Whether the checkout, uncommitted and new files included, differs from `base` in a file a platform's pictures can show. */
export const touched = (platform, base) => Boolean(git('diff', '--name-only', base, ...files(platform)) || git('ls-files', '--others', '--exclude-standard', ...files(platform)))

/** What a commit's pictures are drawn from, by content: 12 hex digits, the same for two commits that differ elsewhere. */
export const drawnFrom = (platform, commit) => createHash('sha256').update(git('diff-tree', '-r', NOTHING, commit, ...files(platform))).digest('hex').slice(0, 12)

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const { base, head } = parseArgs({ options: { base: { type: 'string' }, head: { type: 'string' } } }).values
  if (!base) throw new Error('changed.mjs needs --base <commit>')
  const all = await Promise.all(Object.keys(platforms).map(async (name) => ({ name, platform: await import(`./${name}.mjs`) })))
  const found = all.filter(({ platform }) => touched(platform, base))
  const list = JSON.stringify(found.map(({ name }) => name))
  console.log(list)
  const outputs = [`platforms=${list}`, ...(head ? found.map(({ name, platform }) => `${name}=${drawnFrom(platform, head)}`) : [])]
  if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, `${outputs.join('\n')}\n`)
}
