#!/usr/bin/env node
// Repository rules no language linter reaches (docs/guides/clean-code.md#lint-rules), as fast `git grep` checks over
// tracked files. Each message names the fix. `--staged` checks only the files the commit changes, as the index holds
// them (a merge: only those that differ from both sides), and adds the checks that read the staged diff; the
// pre-commit hook runs it that way, CI over the whole tree.
import { execFileSync } from 'node:child_process'
import { existsSync, lstatSync, readFileSync, readlinkSync, realpathSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'

/** The checks. `grep` ones list `path:line:text` matches of `pattern` in `paths`; `run` ones return findings. */
export const CHECKS = [
  {
    name: 'tracing-error-format',
    // `error = %e`, `err = ?e`, and the shorthand `%error` / `?e` as a macro argument.
    pattern: String.raw`(^|[^A-Za-z_])(error|err|e) = (%|\?[A-Za-z_])|[(,]\s*[%?](e|err|error)\s*[,)]`,
    paths: ['host/*.rs'],
    message: 'Log an error as `error = format!("{e:#}")`: `%e` / `?e` drop anyhow\'s context chain (AGENTS.md, language & style; docs/guides/logging.md).',
  },
  {
    name: 'suppress-reason',
    run: (src) => suppressWithoutReason(src),
    message: 'Say why on a `//` comment on the same line or the line above the @Suppress / @SuppressLint (docs/guides/clean-code.md#lint-rules).',
  },
  {
    name: 'agent-file-length',
    run: (src) => tooLong(src, ['AGENTS.md'], 110),
    message: 'AGENTS.md holds only rules needed on every task: move reference detail into docs/ and leave a one-line pointer (AGENTS.md, keeping this file short).',
  },
  {
    name: 'claude-md-link',
    run: (src) => claudeNotLink(src),
    message: 'A CLAUDE.md is a symlink to the AGENTS.md beside it (`ln -sf AGENTS.md CLAUDE.md`), so Codex and Claude Code read one copy: write the rule in AGENTS.md. Not an `@AGENTS.md` import: Claude Code skips an import whose file resolves outside the project, as it does in a Codync bot folder that links the project\'s files (AGENTS.md, keeping this file short).',
  },
  {
    name: 'agent-brands',
    run: (src) => brandDrift(src),
    message: "Keep the agents' brand tables the same (ids, colors, gradient stops and directions) in desktop `components/agent-brands.ts`, CodyncKit `Design/AgentBrand.swift` and Android `AgentIcon.kt`, each row written like the table's others (docs/design/visual-language.md#agent-logos).",
  },
  {
    name: 'prompt-format',
    run: (src) => promptFormat(src),
    message: "Text the host adds to an agent prompt is built by `crate::prompt` as XML tags: `Element::new(Tag::…)` with `.ours()` for Codync's own words and `.data()` for outside ones, `prompt::note(NoteKind::…)` for a note; no `[Codync: …]`, `[Task]`, `«…»` or other bracket header, and no Codync tag written by hand. A new purpose gets a `Tag` (docs/architecture/prompt-format.md). A file in PROMPT_PENDING may keep only its counted old lines until it moves over; lower its count when you take some out.",
  },
  {
    name: 'build-number',
    staged: true,
    run: (src) => src.stagedDiff(['apps/project.yml', '*.pbxproj'])
      .filter((line) => /^[+-](?![+-]{2} ).*CURRENT_PROJECT_VERSION/.test(line)),
    message: 'Leave CURRENT_PROJECT_VERSION alone: Xcode Cloud sets the iOS build number. Bump the version with tools/bump-version.py (AGENTS.md, versioning).',
  },
]

const SUPPRESS = String.raw`@Suppress(Lint)?\(`

/** The bracket headers and quote marks the host's prompts used before `host/src/prompt` (docs/architecture/prompt-format.md). */
const PROMPT_LEGACY = String.raw`\[Codync[: ]|\[Task\]( [A-Za-z"\\{]|["\\]|$)|«|»|\[The user|\[Your chat|\[Group chat|\[Attached files|\[sent files|\[Selected:|\[codync-network\]|\[Login for|\[Connection setup`
/** Where prompt text is written: the host, its crates and the fake agents that read it. */
const PROMPT_PATHS = ['host/src/*.rs', 'host/crates/*.rs', 'host/tests/fixtures/*.py']
/** Where tags may be written. `host/src/prompt` is the builder; `codync-mem` is published on its own and can't depend
 * on the host, so its compaction frames its own `<handoff>`; `prompt_tags.py` is how the fake agents read the tags
 * (and fail a prompt in the old format). */
const PROMPT_OWN = ['host/src/prompt/*', 'host/crates/memory/src/compaction.rs', 'host/tests/fixtures/prompt_tags.py']
/** The tag names, read from the `Variant => "name",` lines of `tag.rs`'s `tags!` list. */
const PROMPT_TAGS = 'host/src/prompt/tag.rs'
const promptTags = (src) => [...src.read(PROMPT_TAGS).matchAll(/^\s*[A-Z]\w* => "([a-z_]+)",$/gm)].map((m) => m[1])
/**
 * Files that still hold old-format prompt lines (or tags written by hand), with how many: each waits for the rest of
 * the XML migration (docs/architecture/prompt-format.md#migration), which takes its count to zero and its entry out.
 * A count may only go down, so no file adds another. What is left is PR 3's: the system prompt and the crates.
 */
const PROMPT_PENDING = {
  'host/crates/network/src/reach.rs': { lines: 2, until: 'PR 3' },
}

/** Old-format prompt lines and hand-written tags, past each file's PROMPT_PENDING count; comment lines aside. */
const promptFormat = (src) => {
  if (!src.exists(PROMPT_TAGS)) return []
  const tags = promptTags(src)
  if (!tags.length) return [`${PROMPT_TAGS}: no tag names read from its tags! list`]
  const pattern = `${PROMPT_LEGACY}|</?(${tags.join('|')})([ >/]|$)`
  const paths = [...PROMPT_PATHS, ...PROMPT_OWN.map((own) => `:(exclude,glob)${own}`)]
  const byFile = new Map()
  for (const line of src.grep(pattern, paths)) {
    const [, file, text] = line.match(/^(.+?):\d+:(.*)$/) ?? []
    if (!file || /^\s*(\/\/|#|\*)/.test(text)) continue
    byFile.set(file, [...(byFile.get(file) ?? []), line])
  }
  const findings = []
  for (const [file, lines] of byFile) {
    const allowed = PROMPT_PENDING[file]?.lines ?? 0
    if (lines.length > allowed) findings.push(...(allowed ? [`${file}: ${lines.length} lines, PROMPT_PENDING allows ${allowed}`] : []), ...lines)
  }
  // Whole-tree runs also hold each count to what is left, so a migrated line can't come back.
  for (const [file, { lines }] of Object.entries(PROMPT_PENDING)) {
    const found = byFile.get(file)?.length ?? 0
    if (src.files([file]).length && src.exists(file) && found < lines) findings.push(`${file}: ${found} old-format lines left, PROMPT_PENDING says ${lines}: lower it${found ? '' : ' (take the entry out)'}`)
  }
  return findings
}

/** A gradient's direction as `start>end`, in iOS `UnitPoint` names. */
const DEFAULT_DIRECTION = 'bottomLeading>topTrailing'
const lowerFirst = (word) => word[0].toLowerCase() + word.slice(1)
/** CSS `to top right` as `bottomLeading>topTrailing`. */
const cssDirection = (to) => {
  const words = to.replace(/^to /, '').split(' ')
  const flip = { top: 'bottom', bottom: 'top', left: 'right', right: 'left' }
  const point = (vertical, side) => {
    const horizontal = side && (side === 'left' ? 'leading' : 'trailing')
    return vertical ? vertical + (horizontal ? horizontal[0].toUpperCase() + horizontal.slice(1) : '') : horizontal
  }
  const vertical = words.find((w) => w === 'top' || w === 'bottom')
  const side = words.find((w) => w === 'left' || w === 'right')
  return `${point(vertical && flip[vertical], side && flip[side])}>${point(vertical, side)}`
}
/** `#D97757`, `0xD97757` and `0xFFD97757` all as `D97757`. */
const hexes = (list) => list.split(',').map((c) => c.trim().slice(-6).toUpperCase())
/** Each brand as `id color [stops direction]`. */
const brandRows = (text, pattern, row) => [...text.matchAll(pattern)].map((m) => {
  const { id, color, stops, direction } = row(m)
  return [id, hexes(color)[0], ...(stops ? [hexes(stops).join(','), direction] : [])].join(' ')
})
const BRAND_TABLES = {
  'apps/desktop/src/renderer/components/agent-brands.ts': (text) => brandRows(text,
    /^\s*'?([\w-]+)'?: \{ color: '(#\w+)'(?:, gradient: 'linear-gradient\((to [a-z ]+), ([^)]+)\)')? \},?$/gm,
    ([, id, color, to, stops]) => ({ id, color, stops, direction: to && cssDirection(to) })),
  'apps/ios/Kit/Sources/CodyncKit/Design/AgentBrand.swift': (text) => brandRows(text,
    /"([\w-]+)": AgentBrand\(color: (0x\w+)(?:, gradient: \[([^\]]+)\](?:, start: \.(\w+), end: \.(\w+))?)?\)/g,
    ([, id, color, stops, start, end]) => ({ id, color, stops, direction: start ? `${start}>${end}` : DEFAULT_DIRECTION })),
  'apps/android/app/src/main/kotlin/com/codync/android/AgentIcon.kt': (text) => brandRows(text,
    /"([\w-]+)" to AgentBrand\((0x\w+)(?:, listOf\(([^)]+)\)(?:, Direction\.(\w+))?)?\)/g,
    ([, id, color, stops, direction]) => ({ id, color, stops, direction: direction ? direction.split(/To(?=[A-Z])/).map(lowerFirst).join('>') : DEFAULT_DIRECTION })),
}

/** The brands a table has and another lacks, as `file: row`, once any of the tables changes. */
const brandDrift = (src) => {
  const files = Object.keys(BRAND_TABLES)
  if (!src.files(files).length) return []
  const tables = files.map((file) => new Set(BRAND_TABLES[file](src.read(file))))
  const unread = files.filter((_, i) => !tables[i].size).map((file) => `${file}: no brand rows read`)
  return unread.length ? unread : files.flatMap((file, i) => [...tables[i]].filter((row) => tables.some((other) => !other.has(row))).map((row) => `${file}: ${row}`))
}

/** Kotlin suppressions with no `//` reason on their own line or the line above. */
const suppressWithoutReason = (src) => {
  const findings = []
  let previous = ''
  for (const line of src.grep(SUPPRESS, ['apps/android/*.kt'], ['-B1'])) {
    if (line === '--') { previous = ''; continue }
    const match = line.match(/^(.+?)([:-])(\d+)\2(.*)$/)
    if (!match) continue
    const [, , kind, , text] = match
    if (kind === ':' && new RegExp(SUPPRESS).test(text) && !text.includes('//') && !/^\s*\/\//.test(previous)) findings.push(line)
    previous = text
  }
  return findings
}

const tooLong = (src, files, limit) => src.files(files).flatMap((file) => {
  const lines = src.read(file).split('\n').length - 1
  return lines > limit ? [`${file}: ${lines} lines (limit ${limit})`] : []
})

/** CLAUDE.md files (any folder) that aren't a symlink to the AGENTS.md beside it, or whose AGENTS.md is missing. */
const claudeNotLink = (src) => {
  // A commit that only removes or renames an AGENTS.md leaves the CLAUDE.md beside it dangling: check those too.
  const beside = src.touched(['AGENTS.md', '**/AGENTS.md']).map((agents) => agents.replace(/AGENTS\.md$/, 'CLAUDE.md'))
  const files = new Set([...src.list(['CLAUDE.md', '**/CLAUDE.md']), ...beside.filter((file) => src.exists(file))])
  return [...files].flatMap(claudeLinkFindings(src))
}

const claudeLinkFindings = (src) => (file) => {
  const target = src.link(file)
  if (target !== 'AGENTS.md') return [`${file}: ${target === null ? 'a regular file' : `a link to ${target}`}, not a link to AGENTS.md`]
  const agents = file.replace(/CLAUDE\.md$/, 'AGENTS.md')
  return src.exists(agents) ? [] : [`${file}: links to ${agents}, which is missing`]
}

/** What the checks read: the working tree, or with `staged` the index and only the files the commit changes. */
const source = (cwd, staged) => {
  const git = (args, { emptyOnNoMatch = false } = {}) => {
    try {
      return execFileSync('git', args, { cwd, encoding: 'utf8', maxBuffer: 64 << 20 })
    } catch (error) {
      // git grep exits 1 when nothing matches.
      if (emptyOnNoMatch && error.status === 1) return ''
      throw error
    }
  }
  const lines = (text) => text.split('\n').filter(Boolean)
  /** Whether `file` is in the working tree, a dangling symlink included. */
  const present = (file) => {
    try {
      lstatSync(join(cwd, file))
      return true
    } catch {
      return false
    }
  }
  const noSymlinks = () => git(['config', '--bool', 'core.symlinks'], { emptyOnNoMatch: true }).trim() === 'false'
  const merging = staged && git(['rev-parse', '-q', '--verify', 'MERGE_HEAD'], { emptyOnNoMatch: true }) !== ''
  /** The files matching `paths` the commit changes; in a merge only those that differ from both sides. */
  const changed = (paths) => {
    const ours = lines(git(['diff', '--cached', '--name-only', '--diff-filter=d', '--', ...paths]))
    if (!merging) return ours
    const theirs = new Set(lines(git(['diff', '--cached', '--name-only', 'MERGE_HEAD', '--', ...paths])))
    return ours.filter((file) => theirs.has(file))
  }
  return {
    /** The files of `paths` to check (paths without glob characters): all, or the changed ones when staged. */
    files: (paths) => (staged ? changed(paths) : paths),
    /** Tracked and new files matching the glob `paths`, or the staged changed ones. */
    list: (paths) => {
      const specs = paths.map((path) => `:(glob)${path}`)
      return staged ? changed(specs) : lines(git(['ls-files', '--cached', '--others', '--exclude-standard', '--', ...specs])).filter(present)
    },
    /** With `staged`, every file of the glob `paths` the commit changes, removes or renames; else none (the whole tree is checked). */
    touched: (paths) => (staged ? lines(git(['diff', '--cached', '--name-only', '--', ...paths.map((path) => `:(glob)${path}`)])) : []),
    /** Where a symlink points, or null for a regular file; from the index when staged, or in a checkout without
     * symlinks (Windows: `core.symlinks` false), which keeps a link's target as the file's text. */
    link: (file) => {
      if (staged || noSymlinks()) return git(['ls-files', '-s', '--', file]).startsWith('120000 ') ? git(['show', `:${file}`]) : null
      return lstatSync(join(cwd, file)).isSymbolicLink() ? readlinkSync(join(cwd, file)) : null
    },
    /** `git grep -n -E` output lines; tracked and new files, or the staged changed files from the index. */
    grep(pattern, paths, extra = []) {
      if (!staged) return lines(git(['grep', '--untracked', '-n', ...extra, '-E', pattern, '--', ...paths], { emptyOnNoMatch: true }))
      const files = changed(paths)
      if (!files.length) return []
      return lines(git(['--literal-pathspecs', 'grep', '--cached', '-n', ...extra, '-E', pattern, '--', ...files], { emptyOnNoMatch: true }))
    },
    /** Whether `file` is in the working tree, or in the index when staged. */
    exists: (file) => (staged ? git(['ls-files', '--', file]).trim() !== '' : existsSync(join(cwd, file))),
    /** A file's text, from the index when staged. */
    read: (file) => (staged ? git(['show', `:${file}`]) : readFileSync(join(cwd, file), 'utf8')),
    /** The staged diff of `paths`, without context. */
    stagedDiff: (paths) => git(['diff', '--cached', '-U0', '--', ...paths]).split('\n'),
  }
}

/** Every finding as `[check, lines]`, for the checks that apply. */
export const lint = (cwd, { staged = false } = {}) => {
  const src = source(cwd, staged)
  return CHECKS.filter((check) => staged || !check.staged).flatMap((check) => {
    const found = check.run ? check.run(src) : src.grep(check.pattern, check.paths)
    return found.length ? [[check, found]] : []
  })
}

const main = () => {
  const staged = process.argv.includes('--staged')
  const cwd = execFileSync('git', ['rev-parse', '--show-toplevel'], { encoding: 'utf8' }).trim()
  const findings = lint(cwd, { staged })
  for (const [check, found] of findings) {
    console.error(`${check.name}: ${check.message}`)
    for (const line of found) console.error(`  ${line}`)
  }
  if (findings.length) process.exit(1)
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) main()
