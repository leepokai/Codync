// The CI steps that would save a cache of their own, for `cache-read-only` in tools/repo-lint.mjs: a pull request's helps
// no other run and pushes the shared ones out of the repository's 10 GB (docs/guides/test-stack/ci-caches.md).

/** The one workflow that saves the shared Rust caches. */
const SAVES = '.github/workflows/rust-cache-save.yml'

/** The actions that save one whatever their inputs. */
const ALWAYS_SAVE = ['actions/cache', 'actions/cache/save']
/** The inputs that keep the others from saving, every one of them. */
const READS_ONLY = {
  // And the key of a shared one: without it the step looks for a cache nobody saves.
  'Swatinem/rust-cache': [/^save-if: false$/, /^shared-key: \S/],
  // Android's is saved by the pushes to dev of the workflow that reads it.
  'gradle/actions/setup-gradle': [/^cache-read-only: (true|\$\{\{ github\.ref != 'refs\/heads\/dev' \}\})$/],
  'astral-sh/setup-uv': [/^enable-cache: false$/],
}
/** A setup action's own cache of packages, `cache: npm`. */
const PACKAGES = /^cache: (?!false$)/

/** The lines of the step whose `uses:` stands on line `i` at `column`, trimmed and without their comments. */
const step = (lines, i, column) => {
  const outside = (line) => line.trim() && line.search(/\S/) < column
  // The step's first line is its dash, two columns further out.
  const from = lines.findLastIndex((line, j) => j <= i && outside(line))
  const end = lines.findIndex((line, j) => j > i && outside(line))
  return lines.slice(from, end < 0 ? undefined : end).map((line) => line.replace(/\s#.*$/, '').trim())
}

export const savesCache = (src) => src.list(['.github/**/*.yml', '.github/**/*.yaml']).filter((file) => file !== SAVES).flatMap((file) => {
  const lines = src.read(file).split('\n')
  return lines.flatMap((line, i) => {
    const [, indent, dash = '', action] = line.match(/^(\s*)(- )?uses: ([^@\s]+)@/) ?? []
    if (!action) return []
    const inputs = step(lines, i, indent.length + dash.length)
    const sets = (input) => inputs.some((l) => input.test(l))
    const saves = ALWAYS_SAVE.includes(action) || READS_ONLY[action]?.some((input) => !sets(input)) || (/\/setup-[\w-]+$/.test(action) && sets(PACKAGES))
    return saves ? [`${file}:${i + 1}:${line.trim()}`] : []
  })
})
