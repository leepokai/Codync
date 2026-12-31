// The CI steps that would save a cache of their own, for `cache-read-only` in tools/repo-lint.mjs: a pull request's helps
// no other run and pushes the shared ones out of the repository's 10 GB (docs/guides/test-stack/ci-caches.md).

/** The one workflow that saves the shared Rust caches. */
const SAVES = '.github/workflows/rust-cache-save.yml'

/** The inputs that keep an action from saving, every one of them; none for an action that always saves. */
const READS_ONLY = {
  'Swatinem/rust-cache': [/^save-if: false$/, /^shared-key: \S/],
  // Android's is saved by the pushes to dev of the workflow that reads it.
  'gradle/actions/setup-gradle': [/^cache-read-only: (true|\$\{\{ github\.ref != 'refs\/heads\/dev' \}\})$/],
  'astral-sh/setup-uv': [/^enable-cache: false$/],
  'actions/cache': [],
  'actions/cache/save': [],
}
/** A setup action's own cache of packages, `cache: npm`. */
const PACKAGES = /^cache: (?!false$)/

/** The lines of the step whose `uses:` stands on line `i` at `column`, trimmed and without their comments. */
const step = (lines, i, column) => {
  const inside = (line) => !line.trim() || line.search(/\S/) >= column
  let from = i
  // The step's first line is its dash, two columns further out.
  while (from > 0 && inside(lines[from])) from -= 1
  const end = lines.findIndex((line, j) => j > i && !inside(line))
  return lines.slice(from, end < 0 ? undefined : end).map((line) => line.replace(/\s#.*$/, '').replace(/^\s*(- )?/, '').trimEnd())
}

export const savesCache = (src) => src.list(['.github/**/*.yml', '.github/**/*.yaml']).filter((file) => file !== SAVES).flatMap((file) => {
  const lines = src.read(file).split('\n')
  return lines.flatMap((line, i) => {
    const [, indent, dash = '', action] = line.match(/^(\s*)(- )?uses: ([^@\s]+)@/) ?? []
    if (!action) return []
    const inputs = step(lines, i, indent.length + dash.length)
    const missing = Object.hasOwn(READS_ONLY, action) && !(READS_ONLY[action].length && READS_ONLY[action].every((input) => inputs.some((l) => input.test(l))))
    const packages = /\/setup-[\w-]+$/.test(action) && inputs.some((l) => PACKAGES.test(l))
    return missing || packages ? [`${file}:${i + 1}:${line.trim()}`] : []
  })
})
