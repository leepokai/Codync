#!/usr/bin/env node
// Keeps images and videos out of git but for the app, site and store artwork of tools/media-policy.json: whatever is
// pushed once stays in every clone for good, and a pull request's screenshots belong to its description
// (docs/guides/after-code-change.md#screenshots).
//   media-check.mjs --pre-push              what a push would add (.githooks/pre-push: its ref lines on stdin)
//   media-check.mjs --range <base> <head>   what <head>'s commits add to <base> (CI: a hook can be skipped)
// Both read what every commit adds, not the last tree: a picture added and deleted again still stays in the history.
// tools/repo-lint.mjs checks the files of the tree with the same `mediaProblem`.
import { execFileSync, spawnSync } from 'node:child_process'
import { readFileSync, realpathSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

const policy = JSON.parse(readFileSync(new URL('./media-policy.json', import.meta.url), 'utf8'))
const MEDIA = new RegExp(`\\.(${policy.extensions.join('|')})$`, 'i')
const HOMES = policy.homes.map((home) => new RegExp(`^(?:${home.path})`))
const FROZEN = new Set(policy.frozen)

export const MEDIA_FIX = 'Upload a pull request\'s screenshot or recording instead: `gh pr edit <n> --attach <file>` (also `gh pr create`, `gh pr comment` and `gh issue …`; no `--attach` in its help: `brew upgrade gh`). When it can\'t be uploaded, leave the picture out and write why in the pull request, with other evidence; never push it to any branch (docs/guides/after-code-change.md#screenshots). Artwork the apps, the site, the stores or the docs ship goes in a folder tools/media-policy.json lists, under its size limit.'

export const isMedia = (path) => MEDIA.test(path)

/** Why git may not hold the image or video `path` of `bytes`, or null. */
export const mediaProblem = (path, bytes) => {
  if (!isMedia(path)) return null
  if (!FROZEN.has(path) && !HOMES.some((home) => home.test(path))) return `${path}: an image or video outside the asset folders`
  return bytes > policy.maxBytes ? `${path}: ${bytes} bytes (limit ${policy.maxBytes}); compress it` : null
}

/** Problems in what the commits of `head` add to those `known` (rev-list arguments) already hold. */
export const addedMedia = (cwd, head, known) => {
  const git = (args, input) => execFileSync('git', args, { cwd, encoding: 'utf8', maxBuffer: 256 << 20, input })
  // Each commit's own files, a merge's against its first parent: `:<modes> <old blob> <new blob> A\0<path>\0`.
  const fields = git(['log', '-z', '--format=', '--raw', '--root', '--no-abbrev', '--no-renames', '--diff-filter=AMT',
    '--diff-merges=first-parent', head, '--not', ...known, '--']).split('\0')
  const added = fields.flatMap((field, i) => (field.startsWith(':') && isMedia(fields[i + 1])
    ? [{ object: field.split(' ')[3], path: fields[i + 1] }] : []))
  if (!added.length) return []
  const sizes = git(['cat-file', '--batch-check=%(objectsize)'], added.map(({ object }) => `${object}\n`).join('')).split('\n')
  return added.map(({ path }, i) => mediaProblem(path, Number(sizes[i]))).filter(Boolean)
}

/** Branches that only hold screenshots. GitHub's "No screenshot branches" ruleset refuses them too. */
const SCREENSHOT_BRANCH = /^refs\/heads\/pr-assets(\/|$)/
const DELETED = /^0+$/

/** Problems in a push, from the lines git gives a pre-push hook: `<local ref> <local sha> <remote ref> <remote sha>`. */
export const pushProblems = (cwd, lines) => lines.split('\n').filter(Boolean).flatMap((line) => {
  const [, sha, remoteRef, remoteSha] = line.split(' ')
  if (DELETED.test(sha)) return []
  const branch = SCREENSHOT_BRANCH.test(remoteRef) ? [`${remoteRef}: a branch for screenshots`] : []
  // Every remote's branches, not only this one's, and what the pushed branch holds now: a fork or a clone that fetched
  // none would count the whole history.
  const held = !DELETED.test(remoteSha) && spawnSync('git', ['cat-file', '-e', remoteSha], { cwd }).status === 0 ? [remoteSha] : []
  return [...branch, ...addedMedia(cwd, sha, ['--remotes', ...held])]
})

const main = () => {
  const [mode, base, head] = process.argv.slice(2)
  const cwd = process.cwd()
  let problems
  if (mode === '--pre-push') problems = pushProblems(cwd, readFileSync(0, 'utf8'))
  else if (mode === '--range' && base && head) problems = addedMedia(cwd, head, [base])
  else {
    console.error('usage: media-check.mjs --pre-push | --range <base> <head>')
    process.exit(2)
  }
  if (!problems.length) return
  console.error(`Images and videos stay out of git. ${MEDIA_FIX}`)
  for (const problem of new Set(problems)) console.error(`  ${problem}`)
  console.error('Take them out of the commits, not only out of the last one: a deleted picture stays in the history.')
  process.exit(1)
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) main()
