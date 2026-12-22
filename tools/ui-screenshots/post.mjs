#!/usr/bin/env node
// Says why a pull request's screens changed (docs/guides/after-code-change.md#ui-screenshots): whoever runs it looks at
// each one, and this posts what they say with the pictures, before and after. CI can't post those itself: GitHub takes
// pictures from a person's login only, not from an Actions token.
//
//   node tools/ui-screenshots/post.mjs <pr> [--from <dir>]                 lists what changed, with a picture of each to look at
//   node tools/ui-screenshots/post.mjs <pr> [--from <dir>] --meant '<screens>: <why>' [--not-meant '<screens>: <why>']   posts it
//
// The options repeat. <screens> are names with commas between them, `*` standing for anything ("chat-*, thread"), one
// platform's alone with it in front ("android/chat-*"); a screen goes to the first reason that names it, and every
// changed one needs a reason. The pictures come from the *UI screenshots* run on the pull request's head; --from adds a
// report run.mjs made on this computer (the iPhone's, which CI draws only for a release).
import { execFileSync } from 'node:child_process'
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { parseArgs } from 'node:util'
import { pair } from './pair.mjs'
import { PNG } from './png.mjs'
import { different, marker, platforms, screenOf, themeOf } from './report.mjs'

/** How many screens a reason shows a picture of, and the comment as a whole (gh takes 50 a command). */
const SHOWN = 3
const MOST = 30

const many = { type: 'string', multiple: true, default: [] }
const { positionals: [pr], values, tokens } = parseArgs({ allowPositionals: true, tokens: true, options: { from: many, meant: many, 'not-meant': many } })
if (!/^\d+$/.test(pr ?? '')) throw new Error('post.mjs needs the number of a pull request')
const gh = (...args) => execFileSync('gh', args, { encoding: 'utf8', maxBuffer: 1 << 26, cwd: import.meta.dirname }).trim()
const out = join(import.meta.dirname, 'out', `pr-${pr}`)
rmSync(out, { recursive: true, force: true })
mkdirSync(join(out, 'pairs'), { recursive: true })

/** The folders of the reports CI made of the pull request's head. */
function fromCi() {
  const head = gh('pr', 'view', pr, '--json', 'headRefOid', '--jq', '.headRefOid')
  // By its file: `gh run list --workflow` knows only what the default branch has.
  const [run] = JSON.parse(gh('api', `repos/{owner}/{repo}/actions/runs?head_sha=${head}&per_page=100`)).workflow_runs.filter(({ path }) => path.startsWith('.github/workflows/ui-screenshots.yml'))
  if (!run) return []
  if (run.status !== 'completed') throw new Error(`the pictures of ${head} are still being taken: ${run.html_url}`)
  const names = gh('api', `repos/{owner}/{repo}/actions/runs/${run.id}/artifacts`, '--jq', '.artifacts[].name').split('\n')
  return Object.keys(platforms).filter((platform) => names.includes(`ui-screenshots-${platform}`)).map((platform) => {
    const dir = join(out, platform)
    gh('run', 'download', String(run.id), '--name', `ui-screenshots-${platform}`, '--dir', dir)
    return dir
  })
}

const read = (file) => (existsSync(file) ? PNG.sync.read(readFileSync(file)) : null)
const reports = [...fromCi(), ...values.from.map((dir) => resolve(dir))].map((dir) => ({ dir, ...JSON.parse(readFileSync(join(dir, 'report.json'), 'utf8')) })).filter(different)
/** Every picture that changed, the biggest change first, each with its file: before and after, or the one side there is. */
const changes = reports.flatMap(({ dir, platform, changed, added, removed }) =>
  [...changed, ...added.map((name) => ({ name, share: 1, what: 'new' })), ...removed.map((name) => ({ name, share: 1, what: 'gone' }))].map(({ name, share, box, what }) => {
    const [before, after] = ['before', 'after'].map((side) => read(join(dir, side, `${name}.png`)))
    const file = `${platform}-${name.replaceAll('/', '-')}.png`
    writeFileSync(join(out, 'pairs', file), PNG.sync.write(before && after ? pair(before, after, box) : (after ?? before)))
    return { screen: `${platform}/${screenOf(name)}`, theme: themeOf(name), share, file, what: what ?? `${(share * 100).toFixed(2)}%` }
  }),
).sort((a, b) => b.share - a.share)
const names = [...new Set(changes.map((change) => change.screen))]
if (!names.length) {
  console.log('No screen changed: nothing to explain.')
  process.exit()
}

const glob = (text) => new RegExp(`^${text.split('*').map((part) => part.replace(/[^\w-]/g, '\\$&')).join('.*')}$`)
const reasons = tokens.filter(({ kind, name }) => kind === 'option' && name !== 'from').map(({ name, value }) => {
  const [, screens, why] = /^([^:]+):\s*(.+)$/s.exec(value) ?? []
  if (!why) throw new Error(`a reason reads '<screens>: <why>', not '${value}'`)
  return { meant: name === 'meant', why, screens: [], patterns: screens.split(',').map((name) => name.trim()).map((name) => glob(name.includes('/') ? name : `*/${name}`)) }
})
if (!reasons.length) {
  for (const name of names) {
    const all = changes.filter((change) => change.screen === name)
    console.log(`${name}: ${all.map(({ theme, what }) => `${theme} ${what}`).join(', ')}\n  ${all.map(({ file }) => join(out, 'pairs', file)).join('\n  ')}`)
  }
  console.log(`\n${names.length} screens changed. Look at each picture, fix what isn't meant, then post the rest with --meant '<screens>: <why>'.`)
  process.exit()
}
const silent = names.filter((name) => {
  const reason = reasons.find(({ patterns }) => patterns.some((pattern) => pattern.test(name)))
  reason?.screens.push(name)
  return !reason
})
if (silent.length) throw new Error(`nobody said why these changed: ${silent.join(', ')}`)
const idle = reasons.find(({ screens }) => !screens.length)
if (idle) throw new Error(`no changed screen is left for '${idle.why}'`)

let left = MOST
const files = []
const body = [marker(reports, true), '### Why these screens changed', '']
for (const { meant, why, screens } of reasons) {
  // One picture a screen, the light one when both changed.
  const covers = screens.map((name) => changes.filter(({ screen }) => screen === name).sort((a, b) => b.theme.localeCompare(a.theme))[0])
  const shown = covers.sort((a, b) => b.share - a.share).slice(0, Math.min(SHOWN, left))
  left -= shown.length
  files.push(...shown.map(({ file }) => file))
  body.push(`**${meant ? 'Meant' : 'Not meant'}**: ${why}`, `Seen on ${screens.map((name) => `\`${name}\``).join(', ')}.`, '')
  body.push(...shown.flatMap(({ screen, theme, file, what }) => [`${screen}, ${theme} (${what})`, `![${screen}, ${theme}: before and after](./${file})`, '']))
}
body.push(`Before is on the left, after on the right, cut to what changed. ${files.length} of ${changes.length} changed pictures are shown; the *UI screenshots* comment links them all.`)
const text = join(out, 'pairs', 'comment.md')
/** The words count, so they are posted even where the pictures can't be uploaded (an old gh, no push access). */
function post() {
  writeFileSync(text, `${body.join('\n')}\n`)
  try {
    return gh('pr', 'comment', pr, '--body-file', text, ...files.flatMap((file) => ['--attach', join(out, 'pairs', file)]))
  } catch (error) {
    if (!files.length) throw error
    console.error(`The pictures could not be uploaded, so the reasons go without them: ${error.stderr || error.message}`)
    writeFileSync(text, `${body.filter((line) => !line.startsWith('![')).join('\n')}\n`)
    return gh('pr', 'comment', pr, '--body-file', text)
  }
}
const url = post()
console.log(url)

// What was said about earlier pictures is folded away: only the newest answer stands.
const query = `query($owner: String!, $repo: String!, $pr: Int!) { viewer { login } repository(owner: $owner, name: $repo) { pullRequest(number: $pr) { comments(last: 100) { nodes { id url body isMinimized author { login } } } } } }`
const { viewer, repository } = JSON.parse(gh('api', 'graphql', '-F', 'owner={owner}', '-F', 'repo={repo}', '-F', `pr=${pr}`, '-f', `query=${query}`)).data
for (const old of repository.pullRequest.comments.nodes) {
  if (old.author?.login !== viewer.login || old.isMinimized || url.endsWith(old.url) || !old.body.startsWith('<!-- ui-screenshots-explained')) continue
  gh('api', 'graphql', '-F', `id=${old.id}`, '-f', 'query=mutation($id: ID!) { minimizeComment(input: { subjectId: $id, classifier: OUTDATED }) { clientMutationId } }')
}
