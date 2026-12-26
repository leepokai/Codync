// Self-check for repo-lint's `manual-map` and `manual-behind` (tools/user-docs.mjs): node tools/user-docs-test.mjs.
// The cases run on files in memory, the last ones on a scratch repository.
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { CHECKS, holds, lint } from './repo-lint.mjs'
import { GUIDE, manualBehind, manualMap } from './user-docs.mjs'

// A git hook runs this with GIT_DIR and friends pointing at the real repository, where the commits below would land.
for (const name of Object.keys(process.env)) if (name.startsWith('GIT_')) delete process.env[name]

let failures = 0
const check = (ok, what) => {
  if (!ok) {
    failures++
    console.error('FAIL', what)
  }
}

const head = '---\ndescription: Read when a test fails.\n---\n'
const row = (page, docs, also = '—') => `| \`${page}\` | What it covers | ${docs} | ${also} |\n`
const chats = row('chats', '[chats](../features/chats.md), [threads](../features/work.md#threads)', '`host/src/chat.rs`')
const work = row('work', '[work](../features/work.md)')
const leftOut = '| [crate](../features/crate.md) | For contributors only |\n'
const guide = (rows, out = leftOut) => `${head}# User manual\n\n## Pages and their sources\n\nHow to read it.\n\n| Page | Covers | Docs | Also read |\n| --- | --- | --- | --- |\n${rows}\n### Feature pages the manual leaves out\n\n| Page | Why |\n| --- | --- |\n${out}`
const CHATS = `${head}# Chats\n\nA chat with a bot. It keeps\nits history ([work](work.md)).\n\n## Sending\n\n- Enter sends a message.\n\n## Analytics\n\n\`sent\` counts messages.\n`
const WORK = `${head}# Work\n\n## Threads\n\nA thread works on a task.\n\n## Pull requests\n\nA thread opens one.\n`
const FILES = {
  'docs/features/README.md': `${head}# Features\n`,
  'docs/features/chats.md': CHATS,
  'docs/features/work.md': WORK,
  'docs/features/crate.md': `${head}# Crate\n\nIts reference.\n`,
  'docs/plans/steps.md': `${head}# Steps\n\nA thread will list its steps.\n`,
  'host/src/chat.rs': '',
  'web/content/docs/chats.mdx': '## Chats\n',
  'web/content/docs/work.mdx': '## Work\n',
  [GUIDE]: guide(chats + work),
}

/** The source repo-lint gives its checks, of a change that leaves `now` (`null`: a file it deletes) where FILES were. */
const source = (now, description) => {
  const files = Object.fromEntries(Object.entries({ ...FILES, ...now }).filter(([, text]) => text !== null))
  const changed = (file) => file in now
  return {
    description,
    files: (paths) => paths,
    tree: () => Object.keys(files),
    exists: (file) => file in files,
    read: (file) => files[file],
    base: { paths: () => Object.keys(now), changed, before: (file) => (changed(file) ? FILES[file] : undefined), read: (file) => FILES[file] },
  }
}

// The tables: each page of the manual and of docs/features stands in them, and what they name exists.
const map = (now = {}) => manualMap(source(now)).join('\n')
check(!map(), `whole tables pass: ${map()}`)
for (const [what, text, problem] of [
  ['a manual page without a row', guide(chats), 'web/content/docs/work.mdx: no row'],
  ['a row without a manual page', guide(chats + work + row('gone', '—')), '`gone` has a row, but there is no web/content/docs/gone.mdx'],
  ['two rows', guide(chats + work + work), '`work` has two rows'],
  ['a feature page in neither table', guide(chats + work, ''), 'docs/features/crate.md: in neither table'],
  ['a feature page in both', guide(chats + work, `${leftOut}| [work](../features/work.md) | For contributors only |\n`), 'docs/features/work.md: in both tables'],
  ['a feature page followed in part', guide(chats + row('work', '—')), 'docs/features/work.md: only #threads is in'],
  ['no reason', guide(chats + work, '| [crate](../features/crate.md) | |\n'), 'needs a link to the page and a reason'],
  ['N/A as the reason', guide(chats + work, '| [crate](../features/crate.md) | N/A |\n'), 'needs a link to the page and a reason'],
  ['one word as the reason', guide(chats + work, '| [crate](../features/crate.md) | Internal |\n'), 'needs a link to the page and a reason'],
  ['a page named without a link', guide(chats + work, `${leftOut}| crate | For contributors only |\n`), 'the row "crate"'],
  ['a code path that is gone', guide(chats + row('work', '[work](../features/work.md)', '`host/src/gone.rs`')), '`work` names host/src/gone.rs'],
  ['a table that is gone', guide(chats + work).replace('Feature pages the manual leaves out', 'Others'), 'is gone'],
]) check(map({ [GUIDE]: text }).includes(problem), `flags ${what}: ${map({ [GUIDE]: text })}`)
const inPart = { [GUIDE]: guide(chats + row('work', '—'), `${leftOut}| [work](../features/work.md) | All but threads: how a pull request is opened |\n`) }
check(!map(inPart), `what is followed in part says why the rest is left out: ${map(inPart)}`)
const details = { 'docs/features/work/steps.md': `${head}# Steps\n`, 'docs/features/crate/inside.md': `${head}# Inside\n` }
check(!map(details), `a detail page goes by its overview: ${map(details)}`)

// A pull request: the docs it changes, and what its description says.
const behind = (now, description) => manualBehind(source(now, description))
const edited = { 'docs/features/chats.md': CHATS.replace('Enter sends', 'Command-Enter sends') }
const flagged = behind(edited)
check(flagged.join() === 'docs/features/chats.md (Sending): read web/content/docs/chats.mdx', `names the docs page, the section and the manual page: ${flagged}`)
check(!behind({ ...edited, 'web/content/docs/chats.mdx': '## Chats\n\nPress Command-Enter.\n' }).length, 'passes with the manual page changed')
check(behind({ ...edited, 'web/content/docs/work.mdx': '## Work\n\nMore.\n' }).length === 1, 'another manual page changed is no answer')
// Each docs page has its own answer, any one of the manual pages that follow it: why is in docs/guides/user-docs.md.
const both = { ...edited, 'docs/features/work.md': WORK.replace('works on a task', 'works on two') }
check(!behind({ ...both, 'web/content/docs/chats.mdx': '## Chats\n\nBoth.\n' }).length, 'one manual page answers for every docs page it follows')
const halfway = behind({ ...both, 'web/content/docs/work.mdx': '## Work\n\nTwo.\n' })
check(halfway.join() === 'docs/features/chats.md (Sending): read web/content/docs/chats.mdx', `a manual page doesn't answer for a docs page it doesn't follow: ${halfway}`)

// The reason: its own line in the description, saying something.
for (const reason of ['the manual says so already', 'only a typo', '只改了錯字', '手冊已經這樣寫']) {
  check(!behind(edited, `## Summary\r\n\r\n### Notes\r\n\r\nManual: N/A: ${reason}\r\n`).length, `passes with the reason "${reason}"`)
}
check(!behind(edited, '- Manual: N/A: only a typo').length, 'the line may be a list item')
for (const body of ['', 'Manual: N/A', 'Manual: N/A:', 'Manual: only a typo', 'Prove: N/A: only a typo', '<!-- Manual: N/A: <what changed, and why> -->', '`Manual: N/A: only a typo` is how',
  // The placeholder of the template and of the finding, pasted as it stands, is no reason either.
  ...['N/A', 'n/a.', '-', 'typo', '沒有', '不用改', '<why>', '<what changed, and why users needn\'t read about it>'].map((reason) => `Manual: N/A: ${reason}`)]) {
  const lines = behind(edited, body)
  check(lines.length === 2 && lines[1].includes('with a reason on it'), `no reason in "${body}", and the finding says so: ${lines}`)
}

// What says the same as before is no change.
for (const [what, now] of [
  ['lines wrapped again', { 'docs/features/chats.md': CHATS.replace('It keeps\nits history', 'It\nkeeps its history') }],
  ['a link to another place', { 'docs/features/chats.md': CHATS.replace('(work.md)', '(work.md#threads)') }],
  ['a section moved within the page', { 'docs/features/chats.md': CHATS.replace(/(## Sending[^#]*)(## Analytics[^#]*)/, '$2$1') }],
  ['a section moved to a detail page', { 'docs/features/chats.md': CHATS.replace(/## Sending[^#]*/, ''), 'docs/features/chats/sending.md': `${head}# Sending\n\nEnter sends a message.\n` }],
  ['a section for contributors', { 'docs/features/chats.md': CHATS.replace('counts messages', 'counts files') }],
  ['a description and a code block', { 'docs/features/chats.md': `${CHATS.replace('a test fails', 'a test hangs')}\n\`\`\`\nA new example.\n\`\`\`\n` }],
  ['a page the manual leaves out', { 'docs/features/crate.md': `${head}# Crate\n\nNew.\n` }],
  ['a page outside the tables', { 'docs/plans/steps.md': `${head}# Steps\n\nNew.\n` }],
  ['code alone', { 'host/src/chat.rs': 'fn main() {}\n' }],
]) check(!behind(now).length, `passes ${what}: ${behind(now)}`)

for (const [what, now, line] of [
  ['a sentence taken out', { 'docs/features/chats.md': CHATS.replace('- Enter sends a message.\n', '') }, 'docs/features/chats.md (Sending): read web/content/docs/chats.mdx'],
  ['a section two manual pages follow', { 'docs/features/work.md': WORK.replace('works on a task', 'works on two') }, 'docs/features/work.md (Threads): read web/content/docs/chats.mdx, web/content/docs/work.mdx'],
  ['a section one of them follows', { 'docs/features/work.md': WORK.replace('opens one', 'opens two') }, 'docs/features/work.md (Pull requests): read web/content/docs/work.mdx'],
  ['a new detail page', { 'docs/features/work/steps.md': `${head}# Steps\n\nA thread shows its steps.\n` }, 'docs/features/work/steps.md: read web/content/docs/work.mdx'],
  ['a plan that got built', { 'docs/plans/steps.md': `${head}# Steps\n`, 'docs/features/work.md': `${WORK}\n## Steps\n\nA thread will list its steps.\n` }, 'docs/features/work.md (Steps): read web/content/docs/work.mdx'],
  ['a feature page that is gone, its row too', { 'docs/features/chats.md': null, [GUIDE]: guide(row('chats', '—') + work) }, 'docs/features/chats.md (Sending): read web/content/docs/chats.mdx'],
  ['a new feature page', { 'docs/features/calls.md': `${head}# Calls\n\nCall a bot.\n`, [GUIDE]: guide(chats + row('work', '[work](../features/work.md), [calls](../features/calls.md)')) }, 'docs/features/calls.md: read web/content/docs/work.mdx'],
]) check(behind(now).join() === line, `flags ${what}: ${behind(now)}`)

// The same through repo-lint, which reads the working tree or the index of a repository.
const repo = mkdtempSync(join(tmpdir(), 'user-docs-'))
const git = (...args) => execFileSync('git', args, { cwd: repo, encoding: 'utf8', stdio: 'pipe' })
const write = (path, text) => {
  mkdirSync(dirname(join(repo, path)), { recursive: true })
  writeFileSync(join(repo, path), text)
}
const found = (rule, options) => (lint(repo, { ...options, only: rule })[0]?.[1] ?? []).join('\n')
try {
  git('init', '-q')
  for (const [path, text] of Object.entries(FILES)) write(path, text)
  git('add', '-A')
  git('-c', 'user.email=t@t', '-c', 'user.name=t', 'commit', '-qm', 'docs')
  const base = git('rev-parse', 'HEAD').trim()
  check(!found('manual-map') && !found('manual-behind', { base }), `nothing changed: ${found('manual-map')} ${found('manual-behind', { base })}`)

  // A page renamed with a new sentence in it, its row with it: what it said before is read under its old name.
  git('mv', 'docs/features/chats.md', 'docs/features/talks.md')
  write('docs/features/talks.md', edited['docs/features/chats.md'])
  write(GUIDE, guide(chats.replace('chats.md', 'talks.md') + row('work', '[work](../features/work.md), [gone](../features/gone.md)')))
  check(found('manual-behind', { base }) === 'docs/features/talks.md (Sending): read web/content/docs/chats.mdx', `asks a pull request for the new sentence alone: ${found('manual-behind', { base })}`)
  check(!found('manual-behind', { base, description: 'Manual: N/A: only a typo' }), 'takes the reason in its description')
  check(!found('manual-behind'), 'without a base (a release into main, a push to dev) there is nothing to ask')
  check(found('docs-links').includes('../features/gone.md: no such file'), `a docs page in the tables that is gone is docs-links' to report: ${found('docs-links')}`)

  // On a commit the tables are read from the index, and only its pull request is asked about the manual.
  check(found('manual-map', { staged: true }).includes('docs/features/talks.md: in neither table'), `the rename is staged and its row isn't: ${found('manual-map', { staged: true })}`)
  git('add', '-A')
  check(!found('manual-map', { staged: true }) && !found('manual-behind', { base, staged: true }), `the index passes: ${found('manual-map', { staged: true })}`)
  write('docs/features/new.md', `${head}# New\n`)
  git('add', '-A')
  check(found('manual-map', { staged: true }) === 'docs/features/new.md: in neither table', `a new feature page in neither table stops its commit: ${found('manual-map', { staged: true })}`)
} finally {
  rmSync(repo, { recursive: true, force: true })
}

// Only CI has the description that can answer it, so only there does it fail.
const asked = CHECKS.find((c) => c.name === 'manual-behind')
check(holds(asked, { GITHUB_ACTIONS: 'true' }) && !holds(asked, {}) && holds(CHECKS.find((c) => c.name === 'manual-map'), {}), 'manual-behind fails in CI and is only said elsewhere')

if (failures) {
  console.error(`${failures} check(s) failed`)
  process.exit(1)
}
console.log('user docs: all checks passed')
