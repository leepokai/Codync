// The one shape of a plan (docs/guides/writing-docs/plans.md): a page of `docs/plans/` says in its frontmatter how far it
// is and opens with the same five sections, and once it is built or dropped it stands in `docs/archive/`. repo-lint's
// `docs-plans` checks it from the text alone.
//
//   node tools/docs-plans.mjs --new <name> "<Title>"            # a new plan from the template, and its line in the index
//   node tools/docs-plans.mjs --archive <name> built|dropped    # moves a finished plan with its detail pages and every link
//   node tools/docs-plans.mjs --index                           # writes the lists of plans/README.md and archive/README.md
import { execFileSync } from 'node:child_process'
import { existsSync, mkdirSync, readdirSync, readFileSync, realpathSync, renameSync, writeFileSync } from 'node:fs'
import { posix } from 'node:path'
import { fileURLToPath } from 'node:url'
import { headingsOf, linksOf, NOT_OURS, proseLines, withoutFrontmatter } from './docs-pages.mjs'

const PLANS = 'docs/plans'
const ARCHIVE = 'docs/archive'
/** Where a plan of each status stands, in the order the index lists them. */
const HOME = { building: PLANS, approved: PLANS, proposed: PLANS, built: ARCHIVE, dropped: ARCHIVE }
const STATUSES = Object.keys(HOME)
const SECTIONS = ['Goal', 'Decided', 'Parts', 'Open decisions', 'Not doing']
const STATES = ['open', 'building', 'built', 'dropped']
const COLUMNS = ['Part', 'State', 'Pull request']
const DATE = /^\d{4}-\d{2}-\d{2}$/
/** An audit or a log of one day in the archive: no plan, so it has no status. */
const DATED_RECORD = /-\d{4}-\d{2}-\d{2}\.md$/
/** The plans still in their old shape: the pull requests that convert them empty this, and the last one deletes it. */
const NOT_CONVERTED = new Set([
  '2026-10-22-ui-and-device-access', 'agent-auto-routing', 'agent-sessions', 'android-app', 'bot-browser',
  'bot-messaging-limits', 'bots-projects-threads', 'callkit', 'cloud-agent-infra', 'cloud-assistant-addresses',
  'codync-cloud', 'codync-cloud-boat-trial', 'codync-cloud-providers', 'codync-cloud-updates',
  'codync-network-next', 'codync-sandbox', 'codync-sandbox-upstream', 'cold-rebase', 'computer-use-split',
  'error-tracking-detail', 'event-box', 'external-sandbox', 'harness-memory', 'host-handoff-state',
  'idle-and-prompt-cache', 'network-request-trust', 'optional-sign-in', 'personal-agent-experience', 'plan-threads',
  'remote-computers-and-groups', 'require-sign-in', 'review-and-ci-flow', 'review-retro-2026-12-27',
  'roster-sections', 'superagent-lessons', 'thread-lifecycle-and-mailbox', 'threads-for-teams', 'trust-domains',
  'unified-conversations', 'voice-architecture', 'voice-call-transcripts', 'web-client', 'windows-remote-screen',
])
const [INDEX_START, INDEX_END] = ['<!-- plans: written by node tools/docs-plans.mjs --index -->', '<!-- /plans -->']

const field = (text, name) => text.match(/^---\n([\s\S]*?)\n---\n/)?.[1].match(new RegExp(`^${name}:[ \\t]*(.*)$`, 'm'))?.[1].trim().replace(/^(["'])(.*)\1$/, '$2')
const isPage = (file, folder) => posix.dirname(file) === folder && file.endsWith('.md') && !file.endsWith('/README.md')
const isRealDate = (text) => DATE.test(text ?? '') && !Number.isNaN(Date.parse(text)) && new Date(text).toISOString().startsWith(text)

/** What a page says before its first section, and each section with its lines. */
const outline = (text) => {
  const body = withoutFrontmatter(text)
  const lines = body.split('\n')
  const heads = headingsOf(body).filter(({ level }) => level === 2)
  const sections = heads.map(({ title, number }, i) => ({ title, lines: lines.slice(number, heads[i + 1] ? heads[i + 1].number - 1 : undefined) }))
  return { opening: lines.slice(0, heads[0] ? heads[0].number - 1 : undefined).join('\n'), sections: sections.filter(({ title }) => title !== 'Contents') }
}

/** The outer list items of a section, each with the lines that go on under it. */
const itemsOf = (lines) => lines.reduce((items, line) => {
  if (/^[-*] /.test(line)) items.push(line.slice(2))
  else if (items.length && /^\s+\S/.test(line)) items[items.length - 1] += ` ${line.trim()}`
  return items
}, [])

const cellsOf = (row) => row.split(/(?<!\\)\|/).slice(1, -1).map((cell) => cell.trim())

/** The rows of the *Parts* table, or `undefined` when it isn't there with its three columns. */
const partsOf = (lines) => {
  const table = lines.filter((line) => line.startsWith('|')).map(cellsOf)
  if (!table.length || COLUMNS.some((column, i) => table[0][i] !== column)) return undefined
  return table.slice(2).map(([part, state, pull = '']) => ({ part, state, pull }))
}

const decidedProblems = (lines) => {
  if (/^None yet\.$/m.test(lines.join('\n'))) return []
  const items = itemsOf(lines)
  if (!items.length) return ['*Decided* lists no decision: `- YYYY-MM-DD: <what>. Why: <reason>.`, or `None yet.`']
  return items.flatMap((item) => {
    const name = `"${item.slice(0, 50)}"`
    const date = item.match(/^(\d{4}-\d{2}-\d{2}|Undated): /)?.[1]
    if (!date || (date !== 'Undated' && !isRealDate(date))) return [`the decision ${name} doesn't open with its date (\`YYYY-MM-DD: \`, or \`Undated: \` when no record has it)`]
    return / Why: \S/.test(item) ? [] : [`the decision ${name} has no \`Why: \` (\`Why: not recorded.\` when no record has it)`]
  })
}

const partProblems = (parts) => parts.flatMap(({ part, state, pull }) => {
  if (!STATES.includes(state)) return [`the part "${part}" is "${state}": a state is ${STATES.join(', ')}`]
  const proven = /#\d+|`[0-9a-f]{7,40}`|not recorded/.test(pull)
  return state === 'built' && !proven ? [`the part "${part}" is built but names no pull request (\`#123\`, a commit, or \`not recorded\`)`] : []
})

/** Where the status and the states of the parts disagree. */
const statusProblem = (status, parts) => {
  const some = (...states) => parts.some(({ state }) => states.includes(state))
  const left = some('open', 'building')
  if (HOME[status] === ARCHIVE) return left ? `it is ${status}, yet a part is open or building` : undefined
  if (!left) return 'no part is left to build, so it is finished: `node tools/docs-plans.mjs --archive <name> built` (or `dropped`)'
  if (status === 'building') return some('building', 'built') ? undefined : 'it is building, yet no part is building or built'
  return some('building', 'built') ? `it is ${status}, yet a part is building or built: the status is \`building\`` : undefined
}

/** The line an archived plan opens with: where a reader finds what stands today, or why it was dropped. */
const closing = (status, opening) => {
  const line = opening.split(/\n\s*\n/).find((paragraph) => paragraph.startsWith(status === 'built' ? '**Now:** ' : '**Dropped:** '))
  if (status === 'dropped') return { line, problem: line ? undefined : 'a dropped plan opens with `**Dropped:** <when and why>`' }
  const now = line && linksOf(line).map(([, target]) => target).filter((target) => target.startsWith('../') && !/^\.\.\/(plans|archive)\//.test(target))
  return { line, now, problem: now?.length ? undefined : 'a built plan opens with `**Now:** ` and a link to the page that says how it works today (docs/features/ or another area)' }
}

const planProblems = (file, text) => {
  const folder = posix.dirname(file)
  const status = field(text, 'status')
  if (!status) return [`no frontmatter \`status\` (${STATUSES.filter((name) => HOME[name] === folder).join(', ')})`]
  if (!HOME[status]) return [`its status is "${status}": it is one of ${STATUSES.join(', ')}`]
  if (HOME[status] !== folder) {
    const name = posix.basename(file, '.md')
    return [folder === PLANS ? `it is ${status}, so it leaves ${PLANS}/: \`node tools/docs-plans.mjs --archive ${name} ${status}\`` : `it is ${status}, so it belongs in ${PLANS}/`]
  }
  const { opening, sections } = outline(text)
  const problems = []
  if (!isRealDate(field(text, 'updated'))) problems.push('no frontmatter `updated: YYYY-MM-DD`')
  if (folder === ARCHIVE) problems.push(closing(status, opening).problem)
  const wrong = SECTIONS.findIndex((title, i) => sections[i]?.title !== title)
  if (wrong >= 0) return [...problems.filter(Boolean), `section ${wrong + 1} is "${sections[wrong]?.title ?? ''}", not "${SECTIONS[wrong]}": a plan opens with ${SECTIONS.join(', ')}, and anything more stands after them`]
  const [goal, decided, partsSection, open, not] = sections
  for (const { title, lines } of [goal, open, not]) if (!lines.join('').trim()) problems.push(`"${title}" is empty (\`None.\` when there is nothing)`)
  problems.push(...decidedProblems(decided.lines))
  const parts = partsOf(partsSection.lines)
  if (!parts?.length) problems.push(`*Parts* has no table \`| ${COLUMNS.join(' | ')} |\` with a row for each part`)
  else problems.push(...partProblems(parts), statusProblem(status, parts))
  return problems.filter(Boolean)
}

/** What a plan's five sections say, a link as its text: moving a link or wrapping a line changes nothing. */
const said = (text) => outline(text).sections.slice(0, SECTIONS.length)
  .map(({ title, lines }) => `${title} ${lines.join(' ')}`).join(' ').replace(/\]\([^)]*\)/g, ']').replace(/\s+/g, ' ')

const isStale = (src, file, text) => {
  const before = src.base?.before(file)
  const updated = field(text, 'updated')
  return before !== undefined && field(before, 'updated') === updated && updated < src.base.date() && said(before) !== said(text)
}

const titleOf = (text) => headingsOf(withoutFrontmatter(text)).find(({ level }) => level === 1)?.title ?? ''
/** A text as a table's cell. */
const cell = (text) => text.replaceAll('|', '\\|')

/** The list a README holds: its plans by status, the newest first. */
const indexOf = (folder, pages) => STATUSES.filter((status) => HOME[status] === folder).flatMap((status) => {
  const rows = pages.filter(({ text }) => field(text, 'status') === status)
    .map(({ file, text }) => ({ file, text, updated: field(text, 'updated') ?? '' }))
    .sort((a, b) => b.updated.localeCompare(a.updated) || a.file.localeCompare(b.file))
  if (!rows.length) return []
  const now = status === 'built'
  return [`### ${status[0].toUpperCase()}${status.slice(1)}`, '',
    `| Plan | Updated | ${now ? 'How it works now' : 'When to read it'} |`, '|---|---|---|',
    ...rows.map(({ file, text, updated }) => {
      const last = now ? (closing(status, outline(text).opening).line ?? '').replace('**Now:** ', '').replace(/\s+/g, ' ').trim() : field(text, 'description') ?? ''
      return `| [${cell(titleOf(text))}](${posix.basename(file)}) | ${updated} | ${cell(last)} |`
    }), '']
})

/** A README with its list written again between the markers. */
const withIndex = (readme, folder, pages) => {
  const [start, end] = [readme.indexOf(INDEX_START), readme.indexOf(INDEX_END)]
  if (start < 0 || end < start) return undefined
  return `${readme.slice(0, start)}${INDEX_START}\n\n${indexOf(folder, pages).join('\n')}\n${readme.slice(end)}`.replace(/\n{3,}/g, '\n\n')
}

const plansIn = (files, folder) => files.filter((file) => isPage(file, folder))

/** repo-lint's `docs-plans`: plans out of shape, finished ones among the open ones, and an index that says something else. */
export const docsPlans = (src) => {
  const files = src.tree([`${PLANS}/**/*.md`, `${ARCHIVE}/**/*.md`])
  if (!src.list([`${PLANS}/**`, `${ARCHIVE}/**`]).length) return []
  const findings = []
  for (const file of files) {
    const text = src.read(file)
    const folder = posix.dirname(file)
    if (![PLANS, ARCHIVE].includes(folder)) {
      if (field(text, 'status')) findings.push(`${file}: a detail page has no \`status\`: the plan above it says it`)
      if (!files.includes(`${folder}.md`)) findings.push(`${file}: there is no ${folder}.md: a detail page stands in the folder named after its plan`)
      continue
    }
    if (!isPage(file, folder)) continue
    if (!field(text, 'status') && (folder === ARCHIVE ? DATED_RECORD.test(file) : NOT_CONVERTED.has(posix.basename(file, '.md')))) continue
    findings.push(...planProblems(file, text).map((problem) => `${file}: ${problem}`))
    if (isStale(src, file, text)) findings.push(`${file}: it says something else now, so set \`updated\` to today`)
  }
  for (const folder of [PLANS, ARCHIVE]) {
    const readme = `${folder}/README.md`
    if (!files.includes(readme)) continue
    const now = src.read(readme)
    if (withIndex(now, folder, src.readAll(plansIn(files, folder))) !== now) findings.push(`${readme}: its list isn't what the plans say: \`node tools/docs-plans.mjs --index\``)
  }
  return findings
}

const TEMPLATE = (title, today) => `---
description: Read before you <do what this plan is about>.
status: proposed
updated: ${today}
---

# ${title}

## Goal

<What is better for whom once this is built, and how anyone can tell.>

## Decided

None yet.

## Parts

| Part | State | Pull request |
|---|---|---|
| <what this part gives, able to merge alone> | open | |

## Open decisions

- <The question.> Recommended: <the answer>, because <reason>.

## Not doing

- <What someone could expect here, and why it is left out.>
`

const git = (...args) => execFileSync('git', args, { encoding: 'utf8', maxBuffer: 64 << 20 })
const tracked = (...paths) => git('ls-files', '-z', '--cached', '--others', '--exclude-standard', '--', ...paths).split('\0').filter((file) => file && existsSync(file))
const fail = (message) => {
  console.error(message)
  process.exit(2)
}

const writeIndexes = () => {
  for (const folder of [PLANS, ARCHIVE]) {
    const readme = `${folder}/README.md`
    const pages = plansIn(tracked(folder), folder).map((file) => ({ file, text: readFileSync(file, 'utf8') }))
    const text = withIndex(readFileSync(readme, 'utf8'), folder, pages)
    if (text === undefined) fail(`${readme} has lost its markers ${INDEX_START} and ${INDEX_END}`)
    writeFileSync(readme, text)
  }
}

/** `text` of the page at `from`, now at `to`, with each relative link aimed at where its page is after `moved`. */
export const relinked = (text, from, to, moved) => {
  const prose = new Set(proseLines(text).map(([number]) => number))
  return text.split('\n').map((line, i) => (prose.has(i + 1)
    ? line.replace(/(\]\()([^)\s#]+)(#[^)\s]*)?((?: "[^"]*")?\))/g, (whole, open, path, anchor = '', close) => {
      if (/^([a-z][a-z+.-]*:|\/|<)/i.test(path)) return whole
      const target = posix.normalize(posix.join(posix.dirname(from), path))
      const now = moved(target)
      if (from === to && now === target) return whole
      return `${open}${posix.relative(posix.dirname(to), now) || posix.basename(now)}${anchor}${close}`
    })
    : line)).join('\n')
}

/** Moves a finished plan and its detail pages to the archive, and every link and mention with it. */
const archive = (name, status) => {
  const page = `${PLANS}/${name}.md`
  if (HOME[status] !== ARCHIVE || !existsSync(page)) fail(`usage: node tools/docs-plans.mjs --archive <a plan of ${PLANS}/> built|dropped`)
  if (existsSync(`${ARCHIVE}/${name}.md`)) fail(`${ARCHIVE}/${name}.md is there already`)
  const moved = (path) => (path === page || path.startsWith(`${PLANS}/${name}/`) || path === `${PLANS}/${name}` ? path.replace(PLANS, ARCHIVE) : path)
  for (const file of tracked('*.md')) {
    const before = readFileSync(file, 'utf8')
    const after = relinked(before, file, moved(file), moved)
    if (after !== before) writeFileSync(file, after)
  }
  const mention = new RegExp(`(?<![\\w./:-])${PLANS}/${name}(?=\\.md|/)`, 'g')
  const files = git('grep', '-lIz', '--untracked', '-F', `${PLANS}/${name}`).split('\0').filter((file) => file && !NOT_OURS.test(file))
  for (const file of files) writeFileSync(file, readFileSync(file, 'utf8').replace(mention, `${ARCHIVE}/${name}`))
  const text = readFileSync(page, 'utf8').replace(/^status:.*$/m, `status: ${status}`).replace(/^updated:.*$/m, `updated: ${today()}`)
  writeFileSync(page, text)
  renameSync(page, `${ARCHIVE}/${name}.md`)
  if (existsSync(`${PLANS}/${name}`)) {
    mkdirSync(`${ARCHIVE}/${name}`, { recursive: true })
    for (const file of readdirSync(`${PLANS}/${name}`)) renameSync(`${PLANS}/${name}/${file}`, `${ARCHIVE}/${name}/${file}`)
  }
  writeIndexes()
  console.log(`${ARCHIVE}/${name}.md: now open it with ${status === 'built' ? '`**Now:** ` and a link to the page that says how it works today, and point code comments at that page too' : '`**Dropped:** ` and why'}, then run --index again`)
}

const today = () => new Date().toLocaleDateString('sv')

const main = () => {
  const [flag, name, value] = process.argv.slice(2)
  process.chdir(git('rev-parse', '--show-toplevel').trim())
  if (flag === '--index') return writeIndexes()
  if (flag === '--archive') return archive(name, value)
  if (flag !== '--new' || !/^[a-z0-9]+(-[a-z0-9]+)*$/.test(name ?? '') || !value) fail('usage: node tools/docs-plans.mjs --new <kebab-case-name> "<Title>" | --archive <name> built|dropped | --index')
  const page = `${PLANS}/${name}.md`
  if (existsSync(page)) fail(`${page} is there already`)
  writeFileSync(page, TEMPLATE(value, today()))
  writeIndexes()
  console.log(page)
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) main()
