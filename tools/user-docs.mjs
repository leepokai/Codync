// The user manual (web/content/docs, codync.dev/docs) in step with the docs it tells users about. Which manual page
// tells which docs page stands once, in the tables of docs/guides/user-docs.md, and these checks read it there:
// `manual-map` keeps the tables whole, `manual-behind` fails a pull request that changes what a docs page says and none
// of the manual pages that tell users the same, unless its description says why. Run by repo-lint
// (docs/guides/user-docs.md#the-check).
import { posix } from 'node:path'
import { headingsOf, linksOf, proseLines, withoutFrontmatter } from './docs-pages.mjs'
import { waiver } from './pr-prove.mjs'

export const GUIDE = 'docs/guides/user-docs.md'
/** The headings of the guide whose first table is read. */
const SOURCES = 'Pages and their sources'
const LEFT_OUT = 'Feature pages the manual leaves out'
const FEATURES = 'docs/features/'
const MANUAL = 'web/content/docs'
const manualFile = (page) => `${MANUAL}/${page}.mdx`
/** Sections of a watched page that are for contributors, by their heading. */
const FOR_CONTRIBUTORS = /^(contents|code|wire|data model|how it is built|validation)$|\b(analytics|telemetry|tests?|testing|verification)\b/i

/** The rows of the first table after the heading `title`, as lists of cells; `undefined` without one. */
const tableUnder = (text, title) => {
  const heading = headingsOf(text).find((h) => h.title === title)
  const lines = heading ? text.split('\n').slice(heading.number) : []
  const start = lines.findIndex((line) => line.startsWith('|'))
  if (start < 0) return undefined
  const end = lines.findIndex((line, i) => i > start && !line.startsWith('|'))
  return lines.slice(start + 2, end < 0 ? undefined : end).map((line) => line.split(/(?<!\\)\|/).slice(1, -1).map((cell) => cell.trim()))
}

/** The docs pages a cell links; `section` is the heading's anchor when the link names one. */
const docsIn = (cell) => linksOf(cell).map(([, target]) => {
  const [path, section] = target.split('#')
  return { file: posix.join(posix.dirname(GUIDE), path), section }
})

/**
 * What the guide's tables say: `manual`, each manual page with the docs whose changes it follows (the *Docs* column),
 * and `leftOut`, the feature pages users needn't read about, with why. `undefined` when a table is gone.
 */
const mapOf = (guide) => {
  const [sources, leftOut] = [tableUnder(guide, SOURCES), tableUnder(guide, LEFT_OUT)]
  if (!sources?.length || !leftOut) return undefined
  return {
    manual: sources.map(([page, , docs = '', also = '']) => ({ page: page.replaceAll('`', ''), docs: docsIn(docs), cells: `${docs} ${also}` })),
    leftOut: leftOut.map(([page, why = '']) => ({ page, file: docsIn(page)[0]?.file, why })),
  }
}

/** The page above a detail page: `docs/features/work/waiting-outside.md` → `docs/features/work.md`. */
const overviewOf = (file) => `${posix.dirname(file)}.md`
const isDetail = (file) => file.split('/').length > 3

/** The manual pages that follow docs page `file`, each with the one section it follows if not all of it. A detail page the
 * table doesn't name goes by its overview's rows. */
const followers = (map, file) => {
  const own = map.manual.flatMap(({ page, docs }) => docs.filter((doc) => doc.file === file).map(({ section }) => ({ page, section })))
  return own.length || !isDetail(file) ? own : followers(map, overviewOf(file))
}
const isLeftOut = (map, file) => map.leftOut.some((row) => row.file === file) || (isDetail(file) && isLeftOut(map, overviewOf(file)))

/** A reason that says something: more than `N/A`, a dash, a `<placeholder>` left as it stood or one word (four characters
 * in Chinese or Japanese). */
export const saysWhy = (text) => {
  const words = text.replace(/<[^>]*>|\bn\/?a\b/gi, ' ').match(/[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}]|[\p{L}\p{N}]+/gu) ?? []
  return words.length >= (/\p{Script=Han}/u.test(text) ? 4 : 2)
}

/** What is wrong with where a feature page stands in the tables, or nothing. */
const featureProblem = (map, file) => {
  const rows = followers(map, file)
  const whole = rows.some(({ section }) => !section)
  if (whole !== isLeftOut(map, file)) return []
  if (whole) return [`${file}: in both tables`]
  if (!rows.length) return [`${file}: in neither table`]
  const sections = rows.map(({ section }) => `#${section}`).join(', ')
  return [`${file}: only ${sections} is in "${SOURCES}": say in "${LEFT_OUT}" why users needn't read about the rest`]
}

/** repo-lint's `manual-map`: a manual page or a feature page the tables miss, and what they name that is gone (a link's
 * target is docs-links' to check). */
export const manualMap = (src) => {
  if (!src.exists(GUIDE) || !src.files([GUIDE, FEATURES, MANUAL]).length) return []
  const map = mapOf(src.read(GUIDE))
  if (!map) return [`${GUIDE}: the table under "${SOURCES}" or "${LEFT_OUT}" is gone`]
  const rows = map.manual.map(({ page }) => page)
  const files = src.tree(['**'])
  const pages = files.filter((file) => posix.dirname(file) === MANUAL && file.endsWith('.mdx')).map((file) => posix.basename(file, '.mdx'))
  const features = files.filter((file) => file.startsWith(FEATURES) && file.endsWith('.md') && file !== `${FEATURES}README.md`)
  const isGone = (path) => !files.some((file) => file === path || file.startsWith(`${path.replace(/\/$/, '')}/`))
  return [
    ...pages.filter((page) => !rows.includes(page)).map((page) => `${manualFile(page)}: no row in "${SOURCES}"`),
    ...rows.filter((page) => !pages.includes(page)).map((page) => `${GUIDE}: \`${page}\` has a row, but there is no ${manualFile(page)}`),
    ...rows.filter((page, i) => rows.indexOf(page) !== i).map((page) => `${GUIDE}: \`${page}\` has two rows`),
    ...features.flatMap((file) => featureProblem(map, file)),
    ...map.leftOut.filter(({ file, why }) => !file || !saysWhy(why)).map(({ page }) => `${GUIDE}: the row "${page}" of "${LEFT_OUT}" needs a link to the page and a reason`),
    ...map.manual.flatMap(({ page, cells }) => [...cells.matchAll(/`([\w.-]+(?:\/[\w.-]+)+\/?)`/g)]
      .filter(([, path]) => isGone(path)).map(([, path]) => `${GUIDE}: \`${page}\` names ${path}, which is gone`)),
  ]
}

/**
 * What a docs page says: its sentences outside code blocks, each with the headings it stands under. A paragraph, list
 * item or table row is read as one line and a link as its text, so wrapping lines again or moving a link changes nothing.
 */
const sentencesOf = (text) => {
  const body = withoutFrontmatter(text)
  const headings = new Map(headingsOf(body).map((h) => [h.number, h]))
  const found = []
  let over = []
  let block = []
  const close = () => {
    const line = block.join(' ').replace(/!?\[([^\]]*)\]\([^)]*\)/g, '$1').replace(/\*\*|__/g, '').replace(/^(?:[-*]|\d+\.)\s+/, '').replace(/\s+/g, ' ').trim()
    block = []
    for (const sentence of line.split(/(?<=[.!?:;。])\s+(?=[\p{Lu}\p{Lo}\p{N}`"“(*])/u)) if (sentence) found.push({ sentence, headings: over })
  }
  for (const [number, line] of proseLines(body)) {
    const heading = headings.get(number)
    // A list item, a table row, a heading and an empty line each end what stood before them.
    if (heading || !line.trim() || /^\s*(?:[-*]\s|\d+\.\s|\|)/.test(line)) close()
    if (heading) over = [...over.filter(({ level }) => level < heading.level), heading]
    else if (line.trim()) block.push(line.trim())
  }
  close()
  return found
}

/**
 * The docs pages a change makes say something else, each with the headings of what changed and the manual pages that
 * follow it. Text that moved to another docs page says what it said before, except out of a plan, which describes what
 * isn't there yet. `was`: the map before the change, for a page it deletes.
 */
const changedDocs = (src, map, was) => {
  const pages = src.base.paths().filter((file) => file.startsWith('docs/') && file.endsWith('.md'))
    .map((file) => ({ file, before: sentencesOf(src.base.before(file) ?? ''), now: src.exists(file) ? sentencesOf(src.read(file)) : [] }))
  const textsOf = (sentences) => new Set(sentences.map(({ sentence }) => sentence))
  const before = textsOf(pages.filter(({ file }) => !file.startsWith('docs/plans/')).flatMap((page) => page.before))
  const now = textsOf(pages.flatMap((page) => page.now))
  return pages.flatMap((page) => {
    const rows = followers(src.exists(page.file) ? map : was, page.file)
    const changed = [...page.now.filter(({ sentence }) => !before.has(sentence)), ...page.before.filter(({ sentence }) => !now.has(sentence))]
      .filter(({ headings }) => !headings.some(({ level, title }) => level > 1 && FOR_CONTRIBUTORS.test(title)))
      .map(({ headings }) => ({ headings, manual: rows.filter(({ section }) => !section || headings.some(({ anchor }) => anchor === section)).map((row) => row.page) }))
      .filter(({ manual }) => manual.length)
    if (!changed.length) return []
    const under = changed.map(({ headings }) => headings.find(({ level }) => level === 2)?.title)
    return [{ file: page.file, sections: [...new Set(under.filter(Boolean))], manual: [...new Set(changed.flatMap(({ manual }) => manual))] }]
  })
}

/** Section titles for a finding line, the first few. */
const inSections = (titles) => (titles.length ? ` (${titles.slice(0, 4).join(', ')}${titles.length > 4 ? ', …' : ''})` : '')

/** repo-lint's `manual-behind`: the docs pages a pull request changes while every manual page that follows them stays as it
 * was, unless the description's `Manual: N/A: <why>` line says why. */
export const manualBehind = (src) => {
  const map = src.base && src.exists(GUIDE) ? mapOf(src.read(GUIDE)) : undefined
  if (!map || saysWhy(waiver(src.description, 'Manual') ?? '')) return []
  // With one of its manual pages changed, whoever wrote that had the manual open for what the docs page says.
  const docs = changedDocs(src, map, mapOf(src.base.read(GUIDE) ?? '') ?? map)
    .filter(({ manual }) => !manual.some((page) => src.base.changed(manualFile(page))))
  if (!docs.length) return []
  return [
    ...docs.map(({ file, sections, manual }) => `${file}${inSections(sections)}: read ${manual.map(manualFile).join(', ')}`),
    ...(src.description === undefined ? [] : ['and the description has no line "Manual: N/A: <why>" with a reason on it (N/A, one word or the <why> as it stands is none)']),
  ]
}
