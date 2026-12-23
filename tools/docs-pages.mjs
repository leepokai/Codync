// The shape of `docs/` (docs/guides/writing-docs.md): every page opens with a frontmatter `description` that says when
// to read it, stays under TOKEN_LIMIT and LINE_LIMIT, opens with its contents when it is long, and is linked from the page
// above it; every link into `docs/` finds its page and heading. Read from the text alone, so repo-lint checks it on every
// pull request and commit. The numbers are the ones Anthropic publishes for Agent Skills (the guide has the sources).
//
//   node tools/docs-pages.mjs --contents [page…]   # writes the contents of these long pages, or of every one
import { execFileSync } from 'node:child_process'
import { existsSync, readFileSync, realpathSync, writeFileSync } from 'node:fs'
import { posix } from 'node:path'
import { fileURLToPath } from 'node:url'

/** A page stays under this many tokens, its frontmatter included, and under this many lines. */
export const TOKEN_LIMIT = 5000
export const LINE_LIMIT = 500
/** The most tokens of a `description`: one is read for every page of a folder. */
const DESCRIPTION_LIMIT = 100
/** A page with more lines than this opens with its contents, so that a reader who takes only its first lines sees all of it. */
const CONTENTS_FROM = 100
/** The pages that broke the rules when they came in. The list only gets shorter. */
export const LONG_PAGES = 'tools/docs-long-pages.txt'
/** What a listed page may gain: a link to the new page that holds the addition, or a corrected link or word. */
const ROOM_FOR_A_LINK = 40
/** Listed pages that may still grow: tables another rule asks for a row in, in the change that makes it true. */
const MAY_GROW = new Set([
  'docs/reference/analytics-events.md', // A new event (`analytics-catalogue`).
  'docs/reference/compatibility.md', // A raised `MIN_APP` or `MIN_HOST`.
])
const PAGES = ['docs/**/*.md']

const WIDE = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}\u3000-\u303f\uff00-\uffef]/u
/**
 * About how many tokens a model reads in `text`: a fixed estimate, so it needs no tokenizer and never changes with one.
 * Four ASCII characters are a token; a Chinese, Japanese or Korean one is a token of its own (bytes / 4 would count
 * three quarters, characters / 4 only a quarter); any other character (an arrow, an accented letter) is half of one.
 */
export const estimateTokens = (text) => {
  let quarters = 0
  for (const character of text) {
    if (character.codePointAt(0) < 128) quarters += 1
    else quarters += WIDE.test(character) ? 4 : 2
  }
  return Math.ceil(quarters / 4)
}

const FRONTMATTER = /^---\n([\s\S]*?)\n---\n/
const bodyTokens = (text) => estimateTokens(text.replace(FRONTMATTER, ''))

/** What is wrong with a page's description, or nothing. */
const descriptionProblem = (text) => {
  const value = text.match(FRONTMATTER)?.[1].match(/^description:[ \t]*(.*)$/m)?.[1].trim()
  if (!value) return 'no frontmatter `description`'
  const quoted = /^(["']).*\1$/.test(value)
  if (!quoted && /: | #/.test(value)) return 'its description holds `: ` or ` #`, which YAML reads as syntax: reword it or quote it'
  if (!/^["']?Read /.test(value)) return 'its description doesn\'t say when to read the page ("Read when …", "Read before …")'
  const tokens = estimateTokens(value)
  return tokens > DESCRIPTION_LIMIT ? `its description is ${tokens} tokens (limit ${DESCRIPTION_LIMIT})` : undefined
}

const lineCount = (text) => text.replace(/\n$/, '').split('\n').length

const pageProblems = (text) => {
  const tokens = estimateTokens(text)
  const lines = lineCount(text)
  return [
    descriptionProblem(text),
    tokens >= TOKEN_LIMIT ? `${tokens} tokens (it stays under ${TOKEN_LIMIT})` : undefined,
    lines >= LINE_LIMIT ? `${lines} lines (it stays under ${LINE_LIMIT})` : undefined,
  ].filter(Boolean)
}

const listed = (text) => new Set((text ?? '').split('\n').filter((line) => line && !line.startsWith('#')))

/** repo-lint's `docs-pages`: pages that break the shape, and what keeps the list of old ones from growing. */
export const docsPages = (src) => {
  const list = listed(src.exists(LONG_PAGES) ? src.read(LONG_PAGES) : '')
  const findings = src.list(PAGES).flatMap((file) => {
    const text = src.read(file)
    const problems = pageProblems(text)
    // Only on a page the change touches: a section that reached dev beside this rule turns no one else's check red.
    if (!list.has(file) && src.base?.changed(file)) problems.push(...contentsProblems(text))
    if (!list.has(file)) return problems.map((problem) => `${file}: ${problem}`)
    if (!problems.length) return [`${file}: complies now, so take its line out of ${LONG_PAGES}`]
    const before = src.base?.before(file)
    const [was, is] = [before === undefined ? Infinity : bodyTokens(before), bodyTokens(text)]
    return is > was + ROOM_FOR_A_LINK && !MAY_GROW.has(file) ? [`${file}: grew from ${was} to ${is} tokens (${ROOM_FOR_A_LINK} are left for a link)`] : []
  })
  const all = new Set(src.tree(PAGES))
  for (const file of list) if (!all.has(file)) findings.push(`${LONG_PAGES}: ${file} is gone, so take out its line`)
  const listBefore = src.base?.read(LONG_PAGES)
  if (listBefore !== undefined) {
    const old = listed(listBefore)
    // A page that moved takes its line along.
    for (const file of list) if (!old.has(src.base.pathOf(file))) findings.push(`${LONG_PAGES}: ${file} was added; the list only gets shorter`)
  }
  return findings
}

/** GitHub's anchor for a heading. */
const anchorOf = (heading) => heading
  .replace(/!?\[([^\]]*)\]\([^)]*\)/g, '$1')
  .trim().toLowerCase()
  .replace(/[^\p{L}\p{N}\p{M}_\- ]/gu, '')
  .replaceAll(' ', '-')

/** The lines of a page outside its code blocks, as `[line number, text]`. */
const proseLines = (text) => {
  let fence
  return text.split('\n').flatMap((line, i) => {
    const mark = line.match(/^\s*(```+|~~~+)/)?.[1]
    if (mark && (!fence || line.trim().startsWith(fence))) {
      fence = fence ? undefined : mark
      return []
    }
    return fence ? [] : [[i + 1, line]]
  })
}

const anchorsOf = (text) => {
  const seen = new Map()
  const anchors = new Set()
  for (const [, line] of proseLines(text)) {
    for (const [, id] of line.matchAll(/<a (?:id|name)="([^"]+)"/g)) anchors.add(id)
    const heading = line.match(/^#{1,6}\s+(.*?)\s*#*$/)?.[1]
    if (heading === undefined) continue
    const anchor = anchorOf(heading)
    const count = seen.get(anchor) ?? 0
    seen.set(anchor, count + 1)
    anchors.add(count ? `${anchor}-${count}` : anchor)
  }
  return anchors
}

const CONTENTS = '## Contents'
/** The page's sections (`##`), as `[line number, heading, anchor]`, the contents aside. */
const sectionsOf = (text) => proseLines(text)
  .filter(([, line]) => /^## /.test(line) && line.trim() !== CONTENTS)
  .map(([number, line]) => [number, line.slice(3).trim()])
  .map(([number, heading]) => [number, heading.replace(/!?\[([^\]]*)\]\([^)]*\)/g, '$1'), anchorOf(heading)])

/** What the contents of a long page lack: themselves, or a section. */
const contentsProblems = (text) => {
  const sections = sectionsOf(text)
  if (lineCount(text) <= CONTENTS_FROM || !sections.length) return []
  const lines = text.split('\n')
  const start = lines.indexOf(CONTENTS)
  if (start < 0 || start >= sections[0][0]) return [`over ${CONTENTS_FROM} lines and doesn't open with its contents`]
  const listed = lines.slice(start, sections[0][0] - 1).join('\n')
  return sections.filter(([, , anchor]) => !listed.includes(`](#${anchor})`)).map(([, heading]) => `its contents lack "${heading}"`)
}

/** The page with its contents written, or written again, above its first section. */
export const withContents = (text) => {
  const sections = sectionsOf(text)
  if (!sections.length) return text
  const lines = text.split('\n')
  const old = lines.indexOf(CONTENTS)
  if (old >= 0) {
    // Only its links: any other text under the heading is the page's own.
    const next = lines.findIndex((line, i) => i > old && line.trim() && !/^- \[.*\]\(#/.test(line))
    lines.splice(old, next - old)
  }
  const first = lines.findIndex((line) => /^## /.test(line))
  lines.splice(first, 0, CONTENTS, '', ...sections.map(([, heading, anchor]) => `- [${heading}](#${anchor})`), '')
  return lines.join('\n')
}

/** The relative links of a page, as `[line number, target]`. */
const linksOf = (text) => proseLines(text).flatMap(([number, line]) =>
  [...line.replace(/`[^`]*`/g, '').matchAll(/\]\(([^)\s]+)(?: "[^"]*")?\)/g)]
    .map(([, target]) => [number, target])
    .filter(([, target]) => !/^([a-z][a-z+.-]*:|\/|<)/i.test(target)))

/** The file a link's address names: without its query, and with `%20` read as a space where it is an escape. */
const pathOf = (address) => {
  const path = address.split('?')[0]
  return /%(?![0-9a-f]{2})/i.test(path) ? path : decodeURI(path)
}

/** The page whose table must lead to `file`: `docs/a/b/c.md` → `docs/a/b.md`, else a README.md on the way up. */
const pageAbove = (file, all) => {
  for (let folder = posix.dirname(file); folder !== '.'; folder = posix.dirname(folder)) {
    for (const page of [`${folder}/README.md`, `${folder}.md`]) if (page !== file && all.has(page)) return page
  }
  return undefined
}

/** Mentions of a page of ours in code, comments and messages; not the end of a URL, of another repository's path or of `<commit>:docs/…`. */
const MENTION = /(?<![\w./:-])docs\/[\w./-]+\.md(?:#[\p{L}\p{N}\p{M}_-]+)?/gu
/** Where a mention is made up (a test's fixtures) or built from another file. */
const NOT_OURS = /-test\.\w+$|\.test\.\w+$|Tests?\.\w+$|^host\/tests\/|^web\/public\//

/** repo-lint's `docs-links`: links and mentions with no page or heading behind them, and pages nothing leads to. */
export const docsLinks = (src) => {
  const files = new Set(src.tree(['**']))
  const folders = new Set([...files].map((file) => posix.dirname(file)))
  const all = new Set([...files].filter((file) => file.startsWith('docs/') && file.endsWith('.md')))
  const anchors = new Map()
  const hasAnchor = (file, anchor) => {
    if (!anchors.has(file)) anchors.set(file, anchorsOf(src.read(file)))
    return anchors.get(file).has(anchor)
  }
  const exists = (path) => files.has(path) || folders.has(path) || [...folders].some((folder) => folder.startsWith(`${path}/`))
  const problem = (path, anchor) => {
    if (!exists(path)) return 'no such file'
    return anchor && path.endsWith('.md') && !hasAnchor(path, anchor) ? 'no such heading' : undefined
  }

  const findings = []
  const linked = new Map()
  for (const file of src.list(['**/*.md'])) {
    for (const [number, target] of linksOf(src.read(file))) {
      const [address, anchor] = target.split('#')
      const path = pathOf(address)
      const to = path ? posix.normalize(posix.join(posix.dirname(file), path)).replace(/\/$/, '') : file
      linked.set(file, (linked.get(file) ?? new Set()).add(to))
      const wrong = to.startsWith('..') ? undefined : problem(to, anchor)
      if (wrong) findings.push(`${file}:${number}: ${target}: ${wrong}`)
    }
  }
  for (const line of src.grep(String.raw`docs/[A-Za-z0-9_./-]+\.md`, ['.'], ['-I'])) {
    const [, file, number, text] = line.match(/^(.+?):(\d+):(.*)$/) ?? []
    if (!file || NOT_OURS.test(file)) continue
    for (const [mention] of text.matchAll(MENTION)) {
      const [path, anchor] = mention.split('#')
      // `docs/x.md` in the root, or in a folder we don't have, is an example or another repository's.
      const ours = files.has(path) || (posix.dirname(path) !== 'docs' && folders.has(posix.dirname(path)))
      const wrong = ours && problem(path, anchor)
      if (wrong) findings.push(`${file}:${number}: ${mention}: ${wrong}`)
    }
  }
  for (const file of src.list(PAGES)) {
    const above = pageAbove(file, all)
    if (!above) continue
    const links = linked.get(above) ?? new Set(linksOf(src.read(above)).map(([, target]) => posix.join(posix.dirname(above), target.split('#')[0])))
    if (!links.has(file)) findings.push(`${file}: ${above} has no link to it`)
  }
  return [...new Set(findings)]
}

const main = () => {
  const [flag, ...pages] = process.argv.slice(2)
  if (flag !== '--contents') {
    console.error('usage: node tools/docs-pages.mjs --contents [page…]')
    process.exit(2)
  }
  const list = listed(existsSync(LONG_PAGES) ? readFileSync(LONG_PAGES, 'utf8') : '')
  const all = () => execFileSync('git', ['ls-files', ...PAGES.map((path) => `:(glob)${path}`)], { encoding: 'utf8' }).split('\n')
    .filter((file) => file && !list.has(file) && contentsProblems(readFileSync(file, 'utf8')).length)
  for (const file of pages.length ? pages : all()) {
    writeFileSync(file, withContents(readFileSync(file, 'utf8')))
    console.log(file)
  }
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) main()
