#!/usr/bin/env node
// Tests the picture comparison (docs/guides/ui-screenshots.md): what counts as a change, when pictures are taken at all,
// and what is said on the pull request. Pictures are a few made-up pixels and `gh` is a stand-in, so nothing leaves here.
//
//   node tools/ui-screenshots/ui-screenshots-test.mjs
import assert from 'node:assert/strict'
import { execFileSync, spawnSync } from 'node:child_process'
import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { drawnFrom } from './changed.mjs'
import { compare } from './compare.mjs'
import { pair } from './pair.mjs'
import { PNG } from './png.mjs'
import { headline, markdown, marker } from './report.mjs'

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

// The digest names the set of changes: the same again for the same pictures, another one when a picture changes otherwise.
{
  const digest = (dot) => compared({ 'light/a': drawn(9, 9), 'light/b': drawn(9, 9) }, { 'light/a': drawn(9, 9, [dot]), 'light/b': drawn(9, 9) }).report.digest
  assert.equal(digest([1, 1]), digest([1, 1]))
  assert.notEqual(digest([1, 1]), digest([2, 1]))
}

// Names reach a comment as plain words, a long table is folded, and a base that failed is said.
{
  const { report } = compared({}, { 'light/<img src=x onerror=1>|`@someone`': drawn(2, 2) }, { note: 'The base could not be drawn whole.' })
  const text = markdown(report, 'https://example.com/page')
  assert.ok(!/[<>@]|\|`/.test(text.split('\n').find((line) => line.includes('someone')).replace(/^\| `|` \| new \|$/g, '')), text)
  assert.match(text, /\[Before and after, side by side\]\(https:\/\/example\.com\/page\)/)
  assert.match(text, /The base could not be drawn whole\./)
  assert.ok(!text.includes('<details>'))
  const many = compared({}, Object.fromEntries(Array.from({ length: 13 }, (_, i) => [`light/s${i}`, drawn(2, 2)])))
  assert.ok(markdown(many.report).includes('<details>'))
  assert.ok(!/[<>@]/.test(markdown({ ...report, same: '<b>@someone</b>' }).split('\n')[0]), 'a count that is no number is plain words too')
}

// A pair is cut to what changed with half of each side around it at least, and shows a whole side where most of it changed.
{
  const small = pair(drawn(1280, 800), drawn(1280, 800), { x: 1200, y: 10, width: 20, height: 20 })
  assert.deepEqual([small.width, small.height], [640 * 2 + 24, 400])
  const whole = pair(drawn(1280, 800), drawn(1280, 900), { x: 0, y: 0, width: 1280, height: 900 })
  assert.deepEqual([whole.width, whole.height], [1280 * 2 + 24, 900])
  const [before, after] = [drawn(300, 300), drawn(300, 300, [[290, 290]])]
  const cut = pair(before, after, { x: 290, y: 290, width: 1, height: 1 })
  assert.equal(cut.data.readUInt32LE(((290 - 150) * cut.width + 150 + 24 + 140) * 4), 0xff0000ff)
}

// `gh`, standing in: notes every call, answers from files, and keeps what is sent to it.
const bin = join(scratch, 'bin')
write(join(bin, 'gh'), `#!/usr/bin/env node
const { appendFileSync, cpSync, existsSync, mkdirSync, readFileSync } = require('node:fs')
const args = process.argv.slice(2), line = args.join(' '), dir = process.env.GH_DIR
const input = args.includes('--input') ? readFileSync(0, 'utf8') : undefined
appendFileSync(dir + '/calls.jsonl', JSON.stringify({ args, input }) + '\\n')
const answer = (name, otherwise) => process.stdout.write(existsSync(dir + '/' + name) ? readFileSync(dir + '/' + name, 'utf8') : otherwise)
if (args[0] === 'pr' && args[1] === 'view') answer('head', JSON.stringify({ headRefOid: 'a'.repeat(40) }))
else if (args[0] === 'pr' && args[1] === 'comment' && args.includes('--attach') && process.env.NO_UPLOAD) process.exit(1)
else if (args[0] === 'pr' && args[1] === 'comment') answer('url', 'https://github.com/o/r/pull/7#issuecomment-9')
else if (args[0] === 'run' && args[1] === 'download') cpSync(dir + '/' + args[args.indexOf('--name') + 1], args[args.indexOf('--dir') + 1], { recursive: true })
else if (line.includes('/artifacts')) answer('artifacts', '')
else if (line.includes('/actions/runs?head_sha=')) answer('runs', '{"workflow_runs":[]}')
else if (line.includes('mutation')) answer('nothing', '{}')
else if (args[1] === 'graphql') answer('mine', '{"data":{"viewer":{"login":"me"},"repository":{"pullRequest":{"comments":{"nodes":[]}}}}}')
else if (args[0] === 'api' && line.includes('--paginate')) answer('comments', '[[]]')
`)
chmodSync(join(bin, 'gh'), 0o755)
function run(script, args, answers = {}, env = {}) {
  const dir = folder()
  for (const [name, text] of Object.entries(answers)) if (typeof text === 'string') write(join(dir, name), text)
    else cpSync(text.dir, join(dir, name), { recursive: true })
  const { status, stdout, stderr } = spawnSync(process.execPath, [join(import.meta.dirname, script), ...args], { encoding: 'utf8', env: { ...process.env, PATH: `${bin}:${process.env.PATH}`, GH_DIR: dir, ...env } })
  const calls = existsSync(join(dir, 'calls.jsonl')) ? readFileSync(join(dir, 'calls.jsonl'), 'utf8').trim().split('\n').map((line) => JSON.parse(line)) : []
  return { status, stdout, stderr, calls }
}

const same = compared({ 'light/a': drawn(9, 9) }, { 'light/a': drawn(9, 9) }).report
const one = compared({ 'light/chat': drawn(400, 400), 'dark/chat': drawn(400, 400), 'light/usage': drawn(400, 400) }, { 'light/chat': drawn(400, 400, [[1, 1]]), 'dark/chat': drawn(400, 400, [[1, 1], [2, 2]]), 'light/usage': drawn(400, 400, [[5, 5]]) })
const twice = compared({ 'light/chat': drawn(400, 400) }, { 'light/chat': drawn(400, 400, [[7, 7]]) }, { platform: 'android' })

// Release and nightly runs keep the iPhone functional tests without scheduling pictures.
{
  const workflow = (name) => readFileSync(new URL(`../../.github/workflows/${name}.yml`, import.meta.url), 'utf8')
  const pictures = workflow('ui-screenshots')
  assert.match(pictures, /branches: \[dev\]/)
  assert.doesNotMatch(pictures, /ui-screenshots-ios|IOS_|needs\.ios|^  ios:/m)
  for (const job of ['desktop', 'desktop-text', 'android', 'android-text']) assert.ok(pictures.includes(`\n  ${job}:`))
  for (const shared of ['CodyncKit/Resources/Languages', 'CodyncUI/Resources/Announcements']) {
    assert.ok(pictures.includes(`apps/ios/Kit/Sources/${shared}/**`), 'shared strings still trigger CI')
  }
  const nightly = workflow('ios-e2e-nightly')
  assert.match(nightly, /ios-e2e\.yml@dev/)
  assert.doesNotMatch(nightly, /ui-screenshots|pictures:/)
  const functional = workflow('ios-e2e')
  assert.match(functional, /branches: \[main\]/)
  assert.match(functional, /^  iphone:/m)
  assert.match(functional, /^  iphone-reconnect:/m)
}

// CI's comment: none while nothing changed, one when something did, and the same one brought up to date after.
{
  const env = { REPO: 'o/r', NUMBER: '7', DESKTOP_PAGE: 'https://github.com/o/r/actions/runs/3/artifacts/4' }
  const comment = (report, comments, more) => run('comment.mjs', [], comments ? { comments: JSON.stringify([comments]) } : {}, { ...env, ...more, DESKTOP_REPORT: report ? JSON.stringify(report) : '' })
  const written = ({ calls }) => calls.filter((call) => call.args.includes('--method')).map(({ args, input }) => [args[args.indexOf('--method') + 1], JSON.parse(input).body])
  assert.deepEqual(written(comment(same)), [])
  assert.deepEqual(written(comment(null)), [])
  const [[method, body]] = written(comment(one.report))
  assert.equal(method, 'POST')
  assert.equal(body.split('\n')[0], `<!-- ui-screenshots desktop:${one.report.digest} -->`)
  assert.match(body, /\| `chat` \| <0\.01% \| <0\.01% \|/)
  const mine = { id: 5, user: { login: 'github-actions[bot]' }, body }
  assert.deepEqual(written(comment(one.report, [mine])), [], 'the same again is no edit')
  const [[again, now]] = written(comment(null, [{ ...mine, id: 4, user: { login: 'someone' } }, mine]))
  assert.equal(again, 'PATCH')
  assert.match(now, /^<!-- ui-screenshots -->\nNo screen changed\.$/m)
  assert.notEqual(comment({ ...one.report, digest: '-->' }).status, 0)
  const elsewhere = comment(one.report, null, { DESKTOP_PAGE: `${env.DESKTOP_PAGE}) @someone` })
  assert.notEqual(elsewhere.status, 0)
  assert.deepEqual(written(elsewhere), [], 'an address that is no artifact of the repository writes nothing')

  // Even an older caller must not ask the Mac running a PR to draw the iPhone.
  assert.deepEqual(written(comment(same, null, { IOS_ASKED: '0123456789ab' })), [])
}

// The reasons: every changed screen needs one, and a pattern may give many the same.
{
  const runs = (status) => JSON.stringify({ workflow_runs: [{ id: 2, status: 'completed', path: '.github/workflows/host.yml' }, { id: 3, status, path: '.github/workflows/ui-screenshots.yml', html_url: 'https://example.com/run' }] })
  const answers = {
    runs: runs('completed'),
    artifacts: 'desktop.html\nui-screenshots-desktop\nui-screenshots-android\n',
    'ui-screenshots-desktop': { dir: one.out },
    'ui-screenshots-android': { dir: twice.out },
  }
  const post = (...args) => run('post.mjs', ['7', ...args], answers)
  const listed = post()
  assert.equal(listed.status, 0, listed.stderr)
  assert.match(listed.stdout, /desktop\/chat: (light|dark) .*\n.*desktop-(light|dark)-chat\.png/)
  assert.match(listed.stdout, /3 screens changed/)
  assert.ok(!listed.calls.some(({ args }) => args[1] === 'comment'))

  const missing = post('--meant', 'desktop/chat: new sides')
  assert.notEqual(missing.status, 0)
  assert.match(missing.stderr, /nobody said why these changed: (android\/chat, desktop\/usage|desktop\/usage, android\/chat)/)
  assert.match(post('--meant', '*: all', '--meant', 'thread: x').stderr, /no changed screen is left for 'x'/)
  assert.match(post('--meant', 'chat').stderr, /a reason reads/)

  const posted = post('--not-meant', 'android/ch*: a font on the runner', '--meant', 'chat, usage: new sides: 8')
  assert.equal(posted.status, 0, posted.stderr)
  const call = posted.calls.find(({ args }) => args[0] === 'pr' && args[1] === 'comment').args
  const body = readFileSync(call[call.indexOf('--body-file') + 1], 'utf8')
  assert.equal(body.split('\n')[0], marker([one.report, twice.report], true))
  assert.match(body, /\*\*Not meant\*\*: a font on the runner\nSeen on `android\/chat`\./)
  assert.match(body, /\*\*Meant\*\*: new sides: 8\nSeen on `desktop\/(chat|usage)`, `desktop\/(chat|usage)`\./)
  const attached = call.filter((_, i) => call[i - 1] === '--attach')
  assert.equal(attached.length, 3)
  for (const file of attached) assert.ok(existsSync(file) && body.includes(`(./${file.split('/').at(-1)})`))
  const unattached = run('post.mjs', ['7', '--meant', '*: new sides'], answers, { NO_UPLOAD: '1' })
  assert.equal(unattached.status, 0, unattached.stderr)
  const words = readFileSync(call[call.indexOf('--body-file') + 1], 'utf8')
  assert.ok(words.includes('new sides') && !words.includes('!['), 'without an upload the words are posted alone')

  assert.match(run('post.mjs', ['7'], { ...answers, runs: runs('in_progress') }).stderr, /still being taken/)
  assert.match(run('post.mjs', ['7']).stdout, /No screen changed/)

  // A report made here answers by what it was drawn from, also when no screen changed, and only while the head has the same.
  const head = execFileSync('git', ['-C', import.meta.dirname, 'rev-parse', 'HEAD'], { encoding: 'utf8' }).trim()
  const commits = { before: head, from: drawnFrom(await import('./desktop.mjs'), head) }
  const made = (after, more = commits) => compared({ 'light/chat': drawn(400, 400) }, { 'light/chat': drawn(400, 400, after) }, { commits: more }).out
  const here = (...args) => run('post.mjs', ['7', '--from', ...args], { head: JSON.stringify({ headRefOid: head, baseRefOid: head }) })
  assert.match(here(made([[1, 1]])).stdout, /1 screens changed/)
  assert.match(here(made([[1, 1]], { from: null })).stderr, /was drawn from other files than the pull request's/)
  assert.match(here(made([], { ...commits, before: '4b825dc642cb6eb9a060e54bf8d69288fbee4904' })).stderr, /another base/)
  for (const [out, args, says] of [[made([[1, 1]]), ['--meant', '*: new sides'], /new sides[^]*Desktop screens: 1 changed, 0 the same/], [made([]), [], /No screen changed[^]*Desktop screens: none changed, 1 the same/]]) {
    const { calls } = here(out, ...args)
    const call = calls.find(({ args }) => args[0] === 'pr' && args[1] === 'comment').args
    const text = readFileSync(call[call.indexOf('--body-file') + 1], 'utf8')
    assert.equal(text.split('\n')[0], `<!-- ui-screenshots-explained desktop:${commits.from} -->`)
    assert.match(text, says)
  }

  // A report a fork's code wrote names a file of this computer: nothing of it is read, let alone uploaded.
  const forged = folder()
  write(join(forged, 'secret.png'), PNG.sync.write(drawn(3, 3)))
  write(join(forged, 'out/report.json'), JSON.stringify({ ...one.report, changed: [], added: ['light/../../../secret'], removed: [] }))
  const taken = run('post.mjs', ['7', '--meant', '*: all'], { ...answers, 'ui-screenshots-desktop': { dir: join(forged, 'out') } })
  assert.match(taken.stderr, /names a picture 'light\/\.\.\/\.\.\/\.\.\/secret'/)
  assert.ok(!taken.calls.some(({ args }) => args[1] === 'comment'))
  write(join(forged, 'out/report.json'), JSON.stringify({ ...one.report, platform: '../outside' }))
  assert.match(run('post.mjs', ['7'], { ...answers, 'ui-screenshots-desktop': { dir: join(forged, 'out') } }).stderr, /unknown platform/)
  write(join(forged, 'out/report.json'), JSON.stringify({ ...one.report, dir: one.out }))
  assert.match(run('post.mjs', ['7'], { ...answers, 'ui-screenshots-desktop': { dir: join(forged, 'out') } }).stderr, /ENOENT/)
  const artifact = { ...answers, 'ui-screenshots-desktop': { dir: join(forged, 'out') } }
  for (const [extra, error] of [
    [{ digest: '000000000000 --> injected' }, /invalid digest/],
    [{ changed: [{ ...one.report.changed[0], share: 'injected' }] }, /invalid change/],
  ]) {
    write(join(forged, 'out/report.json'), JSON.stringify({ ...one.report, ...extra }))
    assert.match(run('post.mjs', ['7'], artifact).stderr, error)
  }
  write(join(one.out, 'report.json'), JSON.stringify({ ...one.report, changed: one.report.changed.map((c) => ({ ...c, what: 'injected' })) }))
  const safe = run('post.mjs', ['7', '--meant', '*: all'], answers)
  assert.equal(safe.status, 0, safe.stderr)
  assert.doesNotMatch(readFileSync(call[call.indexOf('--body-file') + 1], 'utf8'), /injected/)
  rmSync(dirname(dirname(attached[0])), { recursive: true, force: true })
}

// When pictures are taken: none for a change no picture can show, the base's once for all runs, and a broken base holds nothing.
{
  const repo = folder()
  const git = (...args) => execFileSync('git', ['-C', repo, '-c', 'user.name=t', '-c', 'user.email=t@invalid', ...args], { encoding: 'utf8' }).trim()
  git('init', '--quiet')
  const tools = join(repo, 'tools/ui-screenshots')
  for (const file of ['changed.mjs', 'command.mjs', 'compare.mjs', 'png.mjs', 'report.mjs', 'run.mjs', 'text-fit.mjs', 'package.json', 'package-lock.json', '.gitignore', 'node_modules']) cpSync(join(import.meta.dirname, file), join(tools, file), { recursive: true })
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
  if (root !== head && process.env.MEANWHILE) execFileSync(process.execPath, process.argv.slice(1), { env: { ...process.env, MEANWHILE: '', GITHUB_OUTPUT: '' } })
  appendFileSync(process.env.TAKEN, (root === head ? 'after' : 'before') + '\\n')
  const text = readFileSync(root + '/app/screen', 'utf8')
  if (text.startsWith('broken')) throw new Error('the screen is broken')
  const png = new PNG({ width: 4, height: 4 })
  png.data.fill(text.charCodeAt(0))
  mkdirSync(out + '/light')
  writeFileSync(out + '/light/screen.png', PNG.sync.write(png))
}
`)
  for (const phone of ['android', 'ios']) write(join(tools, `${phone}.mjs`), `export const sources = ['app', '${phone}']\nexport const except = ['app/screen', '**/*.test']`)
  const commit = (text) => {
    write(join(repo, 'app/screen'), text)
    git('add', '.')
    git('commit', '--quiet', '-m', text)
    return git('rev-parse', 'HEAD')
  }
  const [taken, cacheHome] = [join(scratch, 'taken'), folder()]
  const take = (base, env = {}) => {
    rmSync(taken, { force: true })
    const output = join(scratch, 'output')
    rmSync(output, { force: true })
    const { status, stdout, stderr } = spawnSync(process.execPath, [join(tools, 'run.mjs'), 'desktop', '--base', base], { encoding: 'utf8', env: { ...process.env, TAKEN: taken, XDG_CACHE_HOME: cacheHome, GITHUB_OUTPUT: output, GITHUB_STEP_SUMMARY: join(scratch, 'summary'), ...env } })
    return { status, stdout, stderr, taken: existsSync(taken) ? readFileSync(taken, 'utf8').trim().split('\n') : [], report: existsSync(output) ? JSON.parse(readFileSync(output, 'utf8').slice('report='.length)) : null }
  }
  const first = commit('one')
  // What CI starts a job for: the platforms a changed file can show on, one not in git yet included.
  const changed = (base) => {
    const output = join(scratch, 'platforms')
    rmSync(output, { force: true })
    const { status, stdout, stderr } = spawnSync(process.execPath, [join(tools, 'changed.mjs'), '--base', base], { encoding: 'utf8', env: { ...process.env, GITHUB_OUTPUT: output } })
    assert.equal(status, 0, stderr)
    assert.equal(readFileSync(output, 'utf8'), `platforms=${stdout}`)
    return JSON.parse(stdout)
  }
  assert.deepEqual(changed(first), [])
  write(join(repo, 'ios/deep/Screen.swift'), 'x')
  assert.deepEqual(changed(first), [], 'iPhone-only edits start no automatic picture jobs')
  write(join(repo, 'android/Screen.kt'), 'x')
  assert.deepEqual(changed(first), ['android'])
  write(join(repo, 'app/screen'), 'two')
  assert.deepEqual(changed(first), ['desktop', 'android'])
  rmSync(join(repo, 'android'), { recursive: true })
  write(join(repo, 'app/screen'), 'one')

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
  assert.match(settled.report.from, /^[0-9a-f]{12}$/)
  const again = take(first)
  assert.deepEqual([again.taken, again.report.digest, again.report.from], [[], settled.report.digest, settled.report.from], 'a committed change is drawn once')
  write(join(repo, 'app/screen'), 'later')
  assert.equal(take(first).report.from, null, 'uncommitted changes are of no commit')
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
