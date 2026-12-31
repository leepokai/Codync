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
// report run.mjs made here (the iPhone's: docs/guides/ui-screenshots.md#the-iphone), which is posted also when it found
// nothing, so that the pull request says so.
import { execFileSync } from 'node:child_process'
import { copyFileSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { parseArgs } from 'node:util'
import { drawnFrom, git } from './changed.mjs'
import { pair } from './pair.mjs'
import { PNG } from './png.mjs'
import { ciPlatforms, different, headline, marked, marker, platforms, screenOf, themeOf } from './report.mjs'

/** How many screens a reason shows a picture of, and the comment as a whole (gh takes 50 a command). */
const SHOWN = 3
const MOST = 30

const many = { type: 'string', multiple: true, default: [] }
const { positionals: [pr], values, tokens } = parseArgs({ allowPositionals: true, tokens: true, options: { from: many, meant: many, 'not-meant': many } })
if (!/^\d+$/.test(pr ?? '')) throw new Error('post.mjs needs the number of a pull request')
const gh = (...args) => execFileSync('gh', args, { encoding: 'utf8', maxBuffer: 1 << 26, cwd: import.meta.dirname }).trim()
const out = join(import.meta.dirname, 'out', `pr-${pr}`)
const pairs = join(out, 'pairs')
rmSync(out, { recursive: true, force: true })
mkdirSync(pairs, { recursive: true })

const { headRefOid: head, baseRefOid: base } = JSON.parse(gh('pr', 'view', pr, '--json', 'headRefOid,baseRefOid'))

/** The folders of the reports CI made of the pull request's head. */
function fromCi() {
  // By its file: `gh run list --workflow` knows only what the default branch has.
  const run = JSON.parse(gh('api', `repos/{owner}/{repo}/actions/runs?head_sha=${head}&per_page=100`)).workflow_runs.find(({ path }) => path.startsWith('.github/workflows/ui-screenshots.yml'))
  if (!run) return []
  if (run.status !== 'completed') throw new Error(`the pictures of ${head} are still being taken: ${run.html_url}`)
  const names = gh('api', `repos/{owner}/{repo}/actions/runs/${run.id}/artifacts`, '--jq', '.artifacts[].name').split('\n')
  return Object.keys(ciPlatforms).filter((platform) => names.includes(`ui-screenshots-${platform}`)).map((platform) => {
    const dir = join(out, platform)
    gh('run', 'download', String(run.id), '--name', `ui-screenshots-${platform}`, '--dir', dir)
    return dir
  })
}

/** A folder's report. The branch's own code wrote it, a fork's too, and a name in it leads to a file that is uploaded: only `<theme>/<screen>` does. */
function open(dir) {
  const report = JSON.parse(readFileSync(join(dir, 'report.json'), 'utf8'))
  if (typeof report.platform !== 'string' || !Object.hasOwn(platforms, report.platform)) throw new Error(`${dir} names an unknown platform`)
  for (const name of [...report.changed.map((change) => change.name), ...report.added, ...report.removed]) {
    if (typeof name !== 'string' || !/^(light|dark)\/[\w-]+$/.test(name)) throw new Error(`${dir} names a picture '${name}', not <theme>/<screen>`)
  }
  if (typeof report.digest !== 'string' || !/^[0-9a-f]{12}$/.test(report.digest)) throw new Error(`${dir} has an invalid digest`)
  // Only local code supplies the words attached to a change in the public comment.
  const changed = report.changed.map(({ name, share, box }) => {
    if (!Number.isFinite(share) || share <= 0 || share > 1 || !box) throw new Error(`${dir} has an invalid change`)
    return { name, share, box }
  })
  return { ...report, changed, dir }
}
/** A report made here, which answers for its platform by what it was drawn from: both sides must match the PR. */
async function made(dir) {
  const report = open(dir)
  const app = await import(`./${report.platform}.mjs`)
  const from = drawnFrom(app, head)
  if (report.from !== from) throw new Error(`${dir} was drawn from other files than the pull request's: commit, push, then run.mjs ${report.platform} again`)
  if (!/^[a-f0-9]{40}$/.test(report.before) || drawnFrom(app, report.before) !== drawnFrom(app, git('merge-base', head, base))) {
    throw new Error(`${dir} was drawn against another base: fetch origin, then run.mjs ${report.platform} again`)
  }
  return { ...report, digest: from }
}

const read = (file) => PNG.sync.read(readFileSync(file))
const here = await Promise.all(values.from.map(made))
const reports = [...fromCi().map(open).filter(different), ...here]
/** Every picture that changed, the biggest change first, each with its file: before and after, or the one side there is. */
const changes = reports.flatMap(({ dir, platform, changed, added, removed }) =>
  [...changed, ...added.map((name) => ({ name, share: 1, what: 'new' })), ...removed.map((name) => ({ name, share: 1, what: 'gone' }))].map(({ name, share, box, what }) => {
    const [before, after] = ['before', 'after'].map((side) => join(dir, side, `${name}.png`))
    const file = `${platform}-${name.replaceAll('/', '-')}.png`
    if (box) writeFileSync(join(pairs, file), PNG.sync.write(pair(read(before), read(after), box)))
    else copyFileSync(what === 'new' ? after : before, join(pairs, file))
    return { screen: `${platform}/${screenOf(name)}`, theme: themeOf(name), share, file, what: what ?? `${(share * 100).toFixed(2)}%` }
  }),
).sort((a, b) => b.share - a.share)
const byScreen = Map.groupBy(changes, ({ screen }) => screen)
if (!byScreen.size && !here.length) {
  console.log('No screen changed: nothing to explain.')
  process.exit()
}

const glob = (text) => new RegExp(`^${text.split('*').map((part) => part.replace(/[^\w-]/g, '\\$&')).join('.*')}$`)
const reasons = tokens.filter(({ kind, name }) => kind === 'option' && name !== 'from').map(({ name, value }) => {
  const [, screens, why] = /^([^:]+):\s*(.+)$/s.exec(value) ?? []
  if (!why) throw new Error(`a reason reads '<screens>: <why>', not '${value}'`)
  return { meant: name === 'meant', why, screens: [], patterns: screens.split(',').map((name) => name.trim()).map((name) => glob(name.includes('/') ? name : `*/${name}`)) }
})
if (!reasons.length && byScreen.size) {
  for (const [name, all] of byScreen) {
    console.log(`${name}: ${all.map(({ theme, what }) => `${theme} ${what}`).join(', ')}\n  ${all.map(({ file }) => join(pairs, file)).join('\n  ')}`)
  }
  console.log(`\n${byScreen.size} screens changed. Look at each picture, fix what isn't meant, then post the rest with --meant '<screens>: <why>'.`)
  process.exit()
}
const silent = [...byScreen.keys()].filter((name) => {
  const reason = reasons.find(({ patterns }) => patterns.some((pattern) => pattern.test(name)))
  reason?.screens.push(name)
  return !reason
})
if (silent.length) throw new Error(`nobody said why these changed: ${silent.join(', ')}`)
const idle = reasons.find(({ screens }) => !screens.length)
if (idle) throw new Error(`no changed screen is left for '${idle.why}'`)

const files = []
const body = [marker(reports, true), `### ${byScreen.size ? 'Why these screens changed' : 'No screen changed'}`, '']
for (const { meant, why, screens } of reasons) {
  // One picture a screen, the light one when both changed.
  const covers = screens.map((name) => byScreen.get(name)).map((all) => all.find(({ theme }) => theme === 'light') ?? all[0])
  const shown = covers.sort((a, b) => b.share - a.share).slice(0, Math.min(SHOWN, MOST - files.length))
  files.push(...shown.map(({ file }) => file))
  body.push(`**${meant ? 'Meant' : 'Not meant'}**: ${why}`, `Seen on ${screens.map((name) => `\`${name}\``).join(', ')}.`, '')
  body.push(...shown.flatMap(({ screen, theme, file, what }) => [`${screen}, ${theme} (${what})`, `![${screen}, ${theme}: before and after](./${file})`, '']))
}
if (files.length) body.push(`Before is on the left, after on the right, cut to what changed. ${files.length} of ${changes.length} changed pictures are shown; the *UI screenshots* comment links those CI drew.`, '')
body.push(...here.map((report) => `Drawn by whoever runs this pull request: ${headline(report)}.`))
const text = join(pairs, 'comment.md')
/** The words count, so they are posted even where the pictures can't be uploaded (an old gh, no push access). */
function post() {
  writeFileSync(text, `${body.join('\n')}\n`)
  try {
    return gh('pr', 'comment', pr, '--body-file', text, ...files.flatMap((file) => ['--attach', join(pairs, file)]))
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
  if (old.author?.login !== viewer.login || old.isMinimized || url.endsWith(old.url) || !marked(old.body, true)) continue
  gh('api', 'graphql', '-F', `id=${old.id}`, '-f', 'query=mutation($id: ID!) { minimizeComment(input: { subjectId: $id, classifier: OUTDATED }) { clientMutationId } }')
}
