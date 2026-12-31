#!/usr/bin/env node
// Tests the picture comparison (docs/guides/ui-screenshots.md): what counts as a change, and when pictures are taken at
// all. Pictures are a few made-up pixels.
//
//   node tools/ui-screenshots/ui-screenshots-test.mjs
import assert from 'node:assert/strict'
import { execFileSync, spawnSync } from 'node:child_process'
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { compare } from './compare.mjs'
import { PNG } from './png.mjs'
import { headline } from './report.mjs'

// A git hook runs this with GIT_DIR and friends pointing at the real repository: cleared, or the scratch one isn't used.
for (const name of Object.keys(process.env)) if (name.startsWith('GIT_')) delete process.env[name]
const scratch = mkdtempSync(join(tmpdir(), 'ui-screenshots-test-'))
process.on('exit', () => rmSync(scratch, { recursive: true, force: true }))
const folder = () => mkdtempSync(join(scratch, 'f'))
const write = (file, data) => {
  mkdirSync(dirname(file), { recursive: true })
  writeFileSync(file, data)
}

/** A grey picture with some pixels of another colour. */
function drawn(width, height, dots = []) {
  const png = new PNG({ width, height })
  png.data.fill(200)
  for (const [x, y] of dots) png.data.writeUInt32LE(0xff0000ff, (y * width + x) * 4)
  return png
}
/** A folder of pictures: `{ 'light/chat': png }`. */
function shots(all) {
  const dir = folder()
  for (const [name, png] of Object.entries(all)) write(join(dir, `${name}.png`), PNG.sync.write(png))
  return dir
}
const compared = (before, after, more) => {
  const out = folder()
  return { out, report: compare({ before: shots(before), after: shots(after), out, platform: 'desktop', ...more }) }
}

// One pixel is a change, and the same picture is none.
{
  const { out, report } = compared(
    { 'light/chat': drawn(100, 60), 'dark/chat': drawn(100, 60), 'light/old': drawn(5, 5) },
    { 'light/chat': drawn(100, 60, [[40, 20], [42, 25]]), 'dark/chat': drawn(100, 60), 'light/new': drawn(5, 5) },
  )
  assert.deepEqual(report.changed, [{ name: 'light/chat', share: 2 / 6000, box: { x: 40, y: 20, width: 3, height: 6 } }])
  assert.deepEqual([report.added, report.removed, report.same], [['light/new'], ['light/old'], 1])
  assert.equal(headline(report), 'Desktop screens: 1 changed, 1 new, 1 gone, 1 the same')
  assert.deepEqual(readdirSync(join(out, 'after/light')).sort(), ['chat.png', 'new.png'])
  assert.match(readFileSync(join(out, 'desktop.html'), 'utf8'), /<section id="light\/chat">.*before.*after/)
}

// A picture that grew differs where it has more, and its share is of the bigger one.
assert.deepEqual(compared({ 'light/a': drawn(10, 10) }, { 'light/a': drawn(10, 20) }).report.changed[0], { name: 'light/a', share: 0.5, box: { x: 0, y: 10, width: 10, height: 10 } })

// Names reach the page as plain words, and a base that failed is said.
{
  const { out } = compared({}, { 'light/<img src=x onerror=1>': drawn(2, 2) }, { note: 'The base could not be drawn whole.' })
  const page = readFileSync(join(out, 'desktop.html'), 'utf8')
  assert.ok(page.includes('_img src_x onerror_1_') && !page.includes('<img src=x'), page)
  assert.match(page, /The base could not be drawn whole\./)
}

// Nothing draws or measures a screen by itself. The one job that does is Android's, whose `if` takes a run by hand that asks for it.
{
  const workflows = new URL('../../.github/workflows/', import.meta.url)
  const text = (name) => readFileSync(new URL(name, workflows), 'utf8')
  assert.deepEqual(readdirSync(workflows).filter((name) => /ui-screenshots\/\w[\w-]*\.mjs/.test(text(name))), ['android-e2e.yml'])
  const [, job] = /^  screens:\n((?: {4}.*\n)+)/m.exec(text('android-e2e.yml'))
  assert.match(job, /^    if: .* && \(inputs\.pictures != '' \|\| inputs\.text-fit\)$/m)
}

// When pictures are taken: none for a change no picture can show, the base's once for all runs, and a broken base holds nothing.
{
  const repo = folder()
  const git = (...args) => execFileSync('git', ['-C', repo, '-c', 'user.name=t', '-c', 'user.email=t@invalid', ...args], { encoding: 'utf8' }).trim()
  git('init', '--quiet')
  const tools = join(repo, 'tools/ui-screenshots')
  for (const file of ['command.mjs', 'compare.mjs', 'png.mjs', 'report.mjs', 'run.mjs', 'text-fit.mjs', 'package.json', 'package-lock.json', '.gitignore', 'node_modules']) cpSync(join(import.meta.dirname, file), join(tools, file), { recursive: true })
  // A platform whose one screen is the file app/screen, with room for ten letters, and which notes where it drew.
  write(join(tools, 'desktop.mjs'), `
import { execFileSync } from 'node:child_process'
import { appendFileSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { PNG } from './png.mjs'
export const sources = ['app']
export const except = ['app/*.test']
export const drawnBy = () => process.env.DRAWN_BY ?? ''
async function stop() {
  process.kill(process.pid, 'SIGTERM')
  await new Promise((resolve) => setImmediate(() => setImmediate(resolve)))
}
export async function measure(root, out, { signal }) {
  const text = readFileSync(root + '/app/screen', 'utf8')
  if (process.env.STOP) await stop()
  signal.throwIfAborted()
  if (text.length <= 10) return
  mkdirSync(out, { recursive: true })
  writeFileSync(out + '/screen.png', '')
  throw new Error('screen: "' + text + '" runs out of its box')
}
export async function take(root, out, head) {
  if (root !== head && process.env.STOP) await stop()
  if (root !== head && process.env.MEANWHILE) execFileSync(process.execPath, process.argv.slice(1), { env: { ...process.env, MEANWHILE: '' } })
  appendFileSync(process.env.TAKEN, (root === head ? 'after' : 'before') + '\\n')
  const text = readFileSync(root + '/app/screen', 'utf8')
  if (text.startsWith('broken')) throw new Error('the screen is broken')
  const png = new PNG({ width: 4, height: 4 })
  png.data.fill(text.charCodeAt(0))
  mkdirSync(out + '/light')
  writeFileSync(out + '/light/screen.png', PNG.sync.write(png))
}
`)
  const commit = (text) => {
    write(join(repo, 'app/screen'), text)
    git('add', '.')
    git('commit', '--quiet', '-m', text)
    return git('rev-parse', 'HEAD')
  }
  const [taken, cacheHome] = [join(scratch, 'taken'), folder()]
  const take = (base, env = {}) => {
    rmSync(taken, { force: true })
    const report = join(tools, 'out/desktop/report.json')
    const { status, stdout, stderr } = spawnSync(process.execPath, [join(tools, 'run.mjs'), 'desktop', '--base', base], { encoding: 'utf8', env: { ...process.env, TAKEN: taken, XDG_CACHE_HOME: cacheHome, ...env } })
    return { status, stdout, stderr, taken: existsSync(taken) ? readFileSync(taken, 'utf8').trim().split('\n') : [], report: existsSync(report) ? JSON.parse(readFileSync(report, 'utf8')) : null }
  }
  const first = commit('one')
  write(join(repo, 'app/unit.test'), 'x')
  write(join(repo, 'docs'), 'x')
  assert.deepEqual(take(first), { status: 0, stdout: 'Desktop screens: nothing changed that a picture can show\n', stderr: '', taken: [], report: null })

  write(join(repo, 'app/screen'), 'two')
  if (process.platform !== 'win32') {
    const stopped = take(first, { STOP: '1' })
    assert.equal(git('worktree', 'list').split('\n').length, 1, 'interrupted base leaves no checkout')
    assert.deepEqual(readdirSync(join(cacheHome, 'codync-ui-screenshots/desktop')), [], 'no interrupted pictures or cache')
    assert.equal(stopped.status, 143)
    assert.equal(stopped.report, null)
  }
  const drew = take(first)
  assert.equal(drew.status, 0, drew.stderr)
  assert.deepEqual(drew.taken, ['after', 'before'])
  assert.deepEqual(drew.report.changed.map(({ name }) => name), ['light/screen'])
  assert.equal(git('worktree', 'list').split('\n').length, 1, 'the base\'s checkout is removed')
  assert.deepEqual(take(first).taken, ['after'], 'the base\'s pictures are kept')
  assert.deepEqual(take(first, { DRAWN_BY: 'another browser' }).taken, ['after', 'before'], 'kept pictures of another browser are not these')
  assert.deepEqual(readdirSync(join(cacheHome, 'codync-ui-screenshots/desktop')).filter((name) => name.startsWith('.')), [])

  const page = join(tools, 'out/desktop/desktop.html')
  assert.ok(existsSync(page))
  write(join(repo, 'app/screen'), 'one')
  assert.deepEqual(take(first).taken, [])
  assert.ok(!existsSync(page), 'a change taken back leaves no report of it')

  const second = commit('two')
  const settled = take(first)
  assert.deepEqual(settled.taken, ['after'])
  const again = take(first)
  assert.deepEqual([again.taken, again.report], [[], settled.report], 'a committed change is drawn once')
  write(join(repo, 'app/screen'), 'later')
  assert.deepEqual([take(first).taken, take(first).taken], [['after'], ['after']], 'uncommitted changes are of no commit, so their pictures aren\'t kept')
  const beside = take(second, { MEANWHILE: '1' })
  assert.equal(beside.status, 0, beside.stderr)
  assert.deepEqual(beside.report.changed.map(({ name }) => name), ['light/screen'], 'two runs draw the same base at once')

  const broken = commit('broken')
  write(join(repo, 'app/screen'), 'mended')
  const mended = take(broken)
  assert.equal(mended.status, 0, mended.stderr)
  assert.deepEqual([mended.report.added, mended.report.note], [['light/screen'], 'The base could not be drawn whole: a screen it lacks counts as new.'])
  assert.deepEqual(take(broken).taken, ['after', 'before'], 'a broken base isn\'t kept')
  write(join(repo, 'app/screen'), 'broken again')
  assert.notEqual(take(first).status, 0, 'the change itself must be drawn')

  // The texts are measured on the checkout as it is. One that doesn't fit fails the run, which names it and what to do
  // and leaves its picture until the next; a run stopped from outside says nothing about any text.
  const measure = (text, env = {}) => {
    write(join(repo, 'app/screen'), text)
    const { status, stdout, stderr } = spawnSync(process.execPath, [join(tools, 'text-fit.mjs'), 'desktop'], { encoding: 'utf8', env: { ...process.env, ...env } })
    const out = join(tools, 'out/desktop-text')
    return { status, stdout, stderr, pictures: existsSync(out) ? readdirSync(out) : [] }
  }
  const fits = { status: 0, stdout: 'Desktop screens: every text fits\n', stderr: '', pictures: [] }
  assert.deepEqual(measure('a name'), fits)
  const cut = measure('a name that goes on')
  assert.deepEqual([cut.status, cut.stdout, cut.pictures], [1, '', ['screen.png']])
  assert.match(cut.stderr, /^Desktop screens: screen: "a name that goes on" runs out of its box\. What to do: docs\/guides\/ui-screenshots\.md#text-that-fits\. Pictures: .*desktop-text\n$/)
  assert.deepEqual(measure('a name'), fits, 'a text that fits again leaves no picture')
  if (process.platform !== 'win32') assert.deepEqual(measure('a name that goes on', { STOP: '1' }), { status: 143, stdout: '', stderr: '', pictures: [] })
}

// The desktop's pictures are kept by the browser that drew them: the installed one, not the one its lock file asks for.
{
  const head = folder()
  write(join(head, 'apps/desktop/package-lock.json'), JSON.stringify({ packages: { 'node_modules/playwright-core': { version: '1.66.0' } } }))
  assert.equal((await import('./desktop.mjs')).drawnBy(head), 'playwright-core 1.66.0')
  write(join(head, 'apps/desktop/node_modules/playwright-core/package.json'), JSON.stringify({ version: '1.64.1' }))
  assert.equal((await import('./desktop.mjs')).drawnBy(head), 'playwright-core 1.64.1')
}

console.log('ui-screenshots: ok')
