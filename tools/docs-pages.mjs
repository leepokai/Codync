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
/** The folders above a detail page, `docs/<area>/<page>/<topic>.md`: a page further down is out of its overview's sight. */
const DEEPEST = 3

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
export const withoutFrontmatter = (text) => text.replace(FRONTMATTER, '')
const bodyTokens = (text) => estimateTokens(withoutFrontmatter(text))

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

const sizeProblems = (text) => {
  const tokens = estimateTokens(text)
  const lines = lineCount(text)
  return [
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
    // Whatever its size, so a page on the list is no exception.
    if (file.split('/').length - 1 > DEEPEST) return [`${file}: a detail page has no pages below it: merge this one into it, or move it up beside it`]
    const problems = [descriptionProblem(text)].filter(Boolean)
    // Sizes and contents only of a page the change touches: two changes that each pass can add up to too much on dev,
    // and that is for the next one to the page to settle, not for everyone's check.
    const touched = src.base?.changed(file)
    if (touched) problems.push(...sizeProblems(text))
    if (touched && !list.has(file)) problems.push(...contentsProblems(text))
    if (!list.has(file)) return problems.map((problem) => `${file}: ${problem}`)
    if (!touched) return []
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
export const proseLines = (text) => {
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

/** A page's headings outside its code blocks, a repeated anchor numbered the way GitHub does. */
export const headingsOf = (text) => {
  const seen = new Map()
  return proseLines(text).flatMap(([number, line]) => {
    const [, marks, title] = line.match(/^(#{1,6})\s+(.*?)\s*#*$/) ?? []
    if (!marks) return []
    const anchor = anchorOf(title)
    const count = seen.get(anchor) ?? 0
    seen.set(anchor, count + 1)
    return [{ number, level: marks.length, title: title.replace(/!?\[([^\]]*)\]\([^)]*\)/g, '$1'), anchor: count ? `${anchor}-${count}` : anchor }]
  })
}

const anchorsOf = (text) => new Set([
  ...headingsOf(text).map(({ anchor }) => anchor),
  ...proseLines(text).flatMap(([, line]) => [...line.matchAll(/<a (?:id|name)="([^"]+)"/g)].map(([, id]) => id)),
])

/** The page's sections (`##`), and the heading of its contents when it has them. */
const outlineOf = (text) => {
  const second = headingsOf(text).filter(({ level }) => level === 2)
  return { sections: second.filter(({ title }) => title !== 'Contents'), contents: second.find(({ title }) => title === 'Contents') }
}

/** What the contents of a long page lack: themselves, or a section. */
const contentsProblems = (text) => {
  const { sections, contents } = outlineOf(text)
  if (lineCount(text) <= CONTENTS_FROM || !sections.length) return []
  if (!contents || contents.number > sections[0].number) return [`over ${CONTENTS_FROM} lines and doesn't open with its contents`]
  const links = text.split('\n').slice(contents.number, sections[0].number - 1).join('\n')
  return sections.filter(({ anchor }) => !links.includes(`](#${anchor})`)).map(({ title }) => `its contents lack "${title}"`)
}

/** The page with its contents written, or written again, above its first section. */
export const withContents = (text) => {
  const { sections, contents } = outlineOf(text)
  if (!sections.length) return text
  const lines = text.split('\n')
  let first = sections[0].number - 1
  if (contents) {
    // Only its links: any other text under the heading is the page's own.
    const start = contents.number - 1
    const next = lines.findIndex((line, i) => i > start && line.trim() && !/^- \[.*\]\(#/.test(line))
    lines.splice(start, next - start)
    if (start < first) first -= next - start
  }
  lines.splice(first, 0, '## Contents', '', ...sections.map(({ title, anchor }) => `- [${title}](#${anchor})`), '')
  return lines.join('\n')
}

/** The relative links of a page, as `[line number, target]`. */
export const linksOf = (text) => proseLines(text).flatMap(([number, line]) =>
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
export const NOT_OURS = /-test\.\w+$|\.test\.\w+$|Tests?\.\w+$|^host\/tests\/|^web\/public\//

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
