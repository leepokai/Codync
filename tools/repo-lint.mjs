#!/usr/bin/env node
// Repository rules no language linter reaches (docs/guides/clean-code.md#lint-rules), as fast `git grep` checks over
// tracked files. Each message names the fix. `--staged` checks only the files the commit changes, as the index holds
// them (a merge: only those that differ from both sides), and adds the checks that read the staged diff; the
// pre-commit hook runs it that way, CI over the whole tree.
import { execFileSync } from 'node:child_process'
import { readFileSync, realpathSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'

/** The checks. `grep` ones list `path:line:text` matches of `pattern` in `paths`; `run` ones return findings. */
export const CHECKS = [
  {
    name: 'tracing-error-format',
    // `error = %e`, `err = ?e`, and the shorthand `%error` / `?e` as a macro argument.
    pattern: String.raw`(^|[^A-Za-z_])(error|err|e) = (%|\?[A-Za-z_])|[(,]\s*[%?](e|err|error)\s*[,)]`,
    paths: ['host/*.rs'],
    message: 'Log an error as `error = format!("{e:#}")`: `%e` / `?e` drop anyhow\'s context chain (CLAUDE.md, host conventions; docs/guides/logging.md).',
  },
  {
    name: 'suppress-reason',
    run: (src) => suppressWithoutReason(src),
    message: 'Say why on a `//` comment on the same line or the line above the @Suppress / @SuppressLint (docs/guides/clean-code.md#lint-rules).',
  },
  {
    name: 'agent-file-length',
    run: (src) => tooLong(src, ['CLAUDE.md', 'AGENTS.md'], 110),
    message: 'CLAUDE.md and AGENTS.md hold only rules needed on every task: move reference detail into docs/ and leave a one-line pointer (CLAUDE.md, keeping this file short).',
  },
  {
    name: 'build-number',
    staged: true,
    run: (src) => src.stagedDiff(['apps/project.yml', '*.pbxproj'])
      .filter((line) => /^[+-](?![+-]{2} ).*CURRENT_PROJECT_VERSION/.test(line)),
    message: 'Leave CURRENT_PROJECT_VERSION alone: Xcode Cloud sets the iOS build number. Bump the version with tools/bump-version.py (CLAUDE.md, versioning).',
  },
]

const SUPPRESS = String.raw`@Suppress(Lint)?\(`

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
    /** `git grep -n -E` output lines; tracked and new files, or the staged changed files from the index. */
    grep(pattern, paths, extra = []) {
      if (!staged) return lines(git(['grep', '--untracked', '-n', ...extra, '-E', pattern, '--', ...paths], { emptyOnNoMatch: true }))
      const files = changed(paths)
      if (!files.length) return []
      return lines(git(['--literal-pathspecs', 'grep', '--cached', '-n', ...extra, '-E', pattern, '--', ...files], { emptyOnNoMatch: true }))
    },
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
