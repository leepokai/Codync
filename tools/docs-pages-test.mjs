// Self-check for repo-lint's `docs-pages` and `docs-links` (tools/docs-pages.mjs) and for the commit they compare with:
// node tools/docs-pages-test.mjs. Runs them on a scratch repository.
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { estimateTokens, LONG_PAGES, withContents } from './docs-pages.mjs'
import { changeBase, lint } from './repo-lint.mjs'

// A git hook runs this with GIT_DIR and friends pointing at the real repository, where the commits below would land.
for (const name of Object.keys(process.env)) if (name.startsWith('GIT_')) delete process.env[name]

let failures = 0
const check = (ok, what) => {
  if (!ok) {
    failures++
    console.error('FAIL', what)
  }
}

const repo = mkdtempSync(join(tmpdir(), 'docs-pages-'))
const git = (...args) => execFileSync('git', args, { cwd: repo, encoding: 'utf8', stdio: 'pipe' })
const write = (path, text) => {
  mkdirSync(dirname(join(repo, path)), { recursive: true })
  writeFileSync(join(repo, path), text)
}
const commit = () => {
  git('add', '-A')
  git('-c', 'user.email=t@t', '-c', 'user.name=t', 'commit', '-qm', 'docs')
  return git('rev-parse', 'HEAD').trim()
}
const found = (rule, options) => lint(repo, { ...options, only: rule })[0]?.[1] ?? []
const head = '---\ndescription: Read when a test fails.\n---\n'

try {
  git('init', '-q')
  write('docs/design/visual-language.md', `${head}# Colors\n`)
  const start = commit()
  check(estimateTokens('abcdefgh') === 2 && estimateTokens('測試文件') === 4 && estimateTokens('→é') === 1, 'counts Chinese characters as tokens, not bytes')

  write('docs/README.md', `${head}[Tests](guides/tests.md) [colors](design/visual-language.md)\n`)
  write('docs/guides/tests.md', `${head}# Tests\n\n## Flaky ones: why?\n\n[Why](#flaky-ones-why)\n\`\`\`\n[not a link](gone.md)\n\`\`\`\n`)
  check(!found('docs-pages').length && !found('docs-links').length, `a short page with a description passes: ${found('docs-pages')} ${found('docs-links')}`)

  for (const [text, problem, sized] of [
    ['# Tests\n', 'no frontmatter'],
    ['---\ndescription:\n---\n# Tests\n', 'no frontmatter'],
    ['---\ndescription: About tests.\n---\n', 'when to read'],
    ['---\ndescription: Read when: a test fails.\n---\n', 'YAML'],
    [`---\ndescription: Read when ${'a test fails '.repeat(40)}\n---\n`, 'its description is'],
    [`${head}${'word '.repeat(4000)}`, 'under 5000', true],
    [`${head}${'測試'.repeat(2500)}`, 'under 5000', true],
    [`${head}${'a\n'.repeat(500)}`, 'under 500)', true],
  ]) {
    write('docs/guides/tests.md', text)
    const flagged = (options) => found('docs-pages', options).some((line) => line.startsWith('docs/guides/tests.md') && line.includes(problem))
    check(flagged({ base: start }), `flags "${problem}": ${found('docs-pages', { base: start })}`)
    // Two pull requests that each pass can add up to a page over a limit: dev stays green, the next change to it splits it.
    check(flagged() === !sized, `without a change to look at, ${sized ? 'no size is' : `"${problem}" is still`} flagged`)
  }

  // On the list a long page passes, until it grows or complies; its new description is no growth.
  const long = 'word '.repeat(4000)
  write('docs/guides/tests.md', long)
  write(LONG_PAGES, '# Older pages.\ndocs/guides/tests.md\n')
  const base = commit()
  check(!found('docs-pages', { base }).length, `a listed page passes: ${found('docs-pages', { base })}`)
  write('docs/guides/tests.md', `${long}[more](tests/more.md)`)
  check(!found('docs-pages', { base }).length, `a listed page takes a link: ${found('docs-pages', { base })}`)
  write('docs/guides/tests.md', long + 'more '.repeat(40))
  check(found('docs-pages', { base }).join().includes('grew'), `flags a listed page that grew: ${found('docs-pages', { base })}`)
  git('add', '-A')
  check(found('docs-pages', { base, staged: true }).join().includes('grew'), 'flags the growth in the index')
  check(!found('docs-pages').length, 'compares nothing without a base')
  write('docs/guides/tests.md', head + long)
  check(!found('docs-pages', { base }).length, `a description is no growth: ${found('docs-pages', { base })}`)
  write('docs/guides/tests.md', `${head}# Tests\n`)
  check(found('docs-pages', { base }).join().includes('complies now'), `asks to take a page that complies off the list: ${found('docs-pages', { base })}`)
  // A listed page may move, its line with it, and still not grow.
  git('mv', '-f', 'docs/guides/tests.md', 'docs/guides/moved.md')
  write('docs/guides/moved.md', long)
  write(LONG_PAGES, 'docs/guides/moved.md\n')
  git('add', '-A')
  check(!found('docs-pages', { base, staged: true }).length && !found('docs-pages', { base }).length, `a listed page moves: ${found('docs-pages', { base })}`)
  write('docs/guides/moved.md', long + 'more '.repeat(40))
  check(found('docs-pages', { base }).join().includes('moved.md: grew'), `a page that moved may not grow: ${found('docs-pages', { base })}`)
  git('mv', '-f', 'docs/guides/moved.md', 'docs/guides/tests.md')
  write('docs/guides/tests.md', long)
  write('docs/guides/new.md', long)
  write(LONG_PAGES, 'docs/guides/tests.md\ndocs/guides/new.md\ndocs/guides/gone.md\n')
  const listing = found('docs-pages', { base }).join('\n')
  check(listing.includes('new.md was added') && listing.includes('gone.md is gone'), `the list only gets shorter: ${listing}`)

  // The base is where the branch left dev; a release into main has none.
  check(changeBase(repo, { env: {} }) === undefined, 'no origin/dev, no base')
  git('update-ref', 'refs/remotes/origin/dev', base)
  check(changeBase(repo, { env: {} }) === base, 'the base is the merge base with origin/dev')
  check(changeBase(repo, { env: { GITHUB_ACTIONS: 'true', GITHUB_BASE_REF: 'main' } }) === undefined, 'a release has no base')
  check(changeBase(repo, { env: { GITHUB_ACTIONS: 'true', GITHUB_BASE_REF: 'dev' } }) === start, 'in CI the base is the first parent')
  const unrelated = git('-c', 'user.email=t@t', '-c', 'user.name=t', 'commit-tree', '-m', 'x', 'HEAD^{tree}').trim()
  git('update-ref', 'refs/remotes/origin/dev', unrelated)
  check(changeBase(repo, { env: {} }) === undefined, 'no base without a common commit (a shallow clone)')
  git('update-ref', '-d', 'refs/remotes/origin/dev')

  // A table that another rule asks for a row in may grow.
  const table = 'docs/reference/compatibility.md'
  write(table, long)
  write(LONG_PAGES, `docs/guides/tests.md\n${table}\n`)
  git('add', '-A')
  const listedTable = commit()
  write(table, long + 'more '.repeat(40))
  check(!found('docs-pages', { base: listedTable }).join().includes(`${table}: grew`), `the compatibility page takes a row: ${found('docs-pages', { base: listedTable })}`)
  rmSync(join(repo, table))

  // A page over 100 lines that the change touches opens with contents that name every section.
  rmSync(join(repo, 'docs/guides/new.md'))
  rmSync(join(repo, LONG_PAGES))
  const sections = `${head}# Tests\n\nWhat they are.\n\nWhere.\n\n## One\n\n${'line\n'.repeat(100)}\n## [Two](#one): why?\n\nend\n`
  write('docs/guides/tests.md', sections)
  check(found('docs-pages', { base }).join().includes('open with its contents'), `asks a long page for its contents: ${found('docs-pages', { base })}`)
  check(!found('docs-pages').length, 'asks nothing of a page the change left alone')
  const written = withContents(sections)
  write('docs/guides/tests.md', written)
  check(!found('docs-pages', { base }).length && !found('docs-links').some((line) => line.includes('tests.md:')), `the written contents pass: ${found('docs-pages', { base })} ${found('docs-links')}`)
  check(written.includes('What they are.\n\nWhere.\n\n## Contents\n\n- [One](#one)\n- [Two: why?](#two-why)\n\n## One\n'), `the contents stand above the first section: ${written.slice(0, 250)}`)
  check(withContents(written) === written, 'writing them again changes nothing')
  check(withContents(written.replace('\n## One\n', '\nMore of it.\n\n## One\n')).includes('Where.\n\nMore of it.\n\n## Contents'), 'text under the contents is kept')
  const tricky = withContents('# Tests\n\n```sh\n## not a section\n```\n\n## Run\n\n## Run\n')
  check(tricky === '# Tests\n\n```sh\n## not a section\n```\n\n## Contents\n\n- [Run](#run)\n- [Run](#run-1)\n\n## Run\n\n## Run\n', `code blocks hold no section, and a repeated one has its own link: ${tricky}`)
  check(withContents(tricky) === tricky, 'writing those again changes nothing')
  write('docs/guides/tests.md', `${written}\n## Three\n`)
  check(found('docs-pages', { base }).join().includes('its contents lack "Three"'), `names a section the contents lack: ${found('docs-pages', { base })}`)

  // Links: every one finds its page and heading, from other files too, and every page has one leading to it.
  write('docs/guides/tests.md', `${head}## 6.7 推播（host → 手機）\n## Twice\n## Twice\n[a](#67-推播host--手機) [b](#twice-1) [c](https://x.dev/gone.md#y) [d](../README.md?plain=1#x) [e](../100%.md)\n`)
  write('docs/100%.md', `${head}# 100%\n`)
  write('docs/README.md', `${head}# x\n[Tests](guides/tests.md) [colors](design/visual-language.md) [all](100%.md)\n`)
  write('host/tests/a.rs', 'let page = "docs/guides/made-up.md";\n')
  write('web/x.ts', '// docs/guides/tests.md#twice, docs/guides/tests.md#67-推播host--手機, https://github.com/a/b/docs/guides/gone.md, main:docs/guides/gone.md\n')
  check(!found('docs-links').length, `finds headings in any language and repeated ones: ${found('docs-links')}`)
  write('web/x.ts', '// docs/guides/tests.md#gone, docs/guides/gone.md\n')
  write('docs/README.md', `${head}[Tests](guides/tests.md#thrice) [gone](gone.md) [colors](design/visual-language.md)\n`)
  write('docs/guides/orphan.md', `${head}# Orphan\n`)
  const broken = found('docs-links').join('\n')
  for (const line of ['web/x.ts:1: docs/guides/tests.md#gone: no such heading', 'web/x.ts:1: docs/guides/gone.md: no such file',
    'docs/README.md:4: guides/tests.md#thrice: no such heading', 'docs/README.md:4: gone.md: no such file',
    'docs/guides/orphan.md: docs/README.md has no link to it']) check(broken.includes(line), `reports "${line}": ${broken}`)
  // Detail pages are one level deep.
  write('docs/guides/tests/one/deep.md', `${head}# Deep\n`)
  check(found('docs-pages').join().includes('docs/guides/tests/one/deep.md: a detail page has no pages below it'), `flags a second level: ${found('docs-pages')}`)
  write(LONG_PAGES, 'docs/guides/tests/one/deep.md\n')
  check(found('docs-pages').join().includes('has no pages below it'), `the list is no exception: ${found('docs-pages')}`)
  rmSync(join(repo, LONG_PAGES))
  rmSync(join(repo, 'docs/guides/tests'), { recursive: true })
  // A detail page belongs in the overview its folder is named after.
  write('docs/guides/tests/one.md', `${head}# One\n`)
  check(found('docs-links').includes('docs/guides/tests/one.md: docs/guides/tests.md has no link to it'), `a detail page needs its overview's link: ${found('docs-links')}`)
} finally {
  rmSync(repo, { recursive: true, force: true })
}

if (failures) {
  console.error(`${failures} check(s) failed`)
  process.exit(1)
}
console.log('docs pages: all checks passed')
