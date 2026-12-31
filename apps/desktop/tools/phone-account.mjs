// `npm run phone-account -- --ios | --android [<udid or adb serial>] [--name <sandbox>]`: signs the Codync Dev on this
// worktree sandbox's iPhone simulator or Android emulator (or on another one, by its udid or serial) into the sandbox's
// Clerk test account, the one `npm run dev` signs the desktop app into, so a phone and the sandbox share an account. The
// app trades the one-time token only while it is signed out (iOS: the CODYNC_DEV_SIGN_IN_TICKET launch variable;
// Android: a file only adb's run-as can write), and this returns once the app says it is in that account: restarted
// during the trade, by a flow that comes next, it would lose the token. The main checkout's Codync Dev keeps your own
// account: there this needs an explicit --name.
import { spawnSync } from 'node:child_process'
import { existsSync, readFileSync, rmSync, statSync } from 'node:fs'
import { homedir } from 'node:os'
import { basename, dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'
import { mintTicket } from './dev-account.mjs'
import { adbPath } from '../../../tools/android-emulator.mjs'
import { openSerial, phones } from '../../../tools/sandbox-phones.mjs'
import { until } from '../../../tools/until.mjs'
import { SANDBOX_PREFIX, sandboxName } from '../src/shared/dev-sandbox.ts'

const root = resolve(dirname(fileURLToPath(import.meta.url)), '../../..')
const { values: flags, positionals: [named] } = parseArgs({ allowPositionals: true, options: { ios: { type: 'boolean' }, android: { type: 'boolean' }, name: { type: 'string' } } })
const IOS_APP = 'com.pokai.Codync.ios.dev'
const ANDROID_APP = 'com.pokai.Codync.android.dev'
/** The file the app leaves in its data once the trade has ended: the signed-in account's email, else what went wrong. */
const OUTCOME = 'dev-sign-in-outcome'

function fail(message) {
  console.error(message)
  process.exit(1)
}

function run(cmd, args, options = {}) {
  const result = spawnSync(cmd, args, { encoding: 'utf8', ...options })
  if (result.status !== 0) fail(`${cmd} ${args.join(' ')} failed: ${(result.stderr || result.stdout || '').trim()}`)
  return result.stdout.trim()
}

/** Starts the iPhone's app with the token; returns what reads its outcome, empty until there is one. */
function signInOnIphone(device, token) {
  const file = join(run('xcrun', ['simctl', 'get_app_container', device, IOS_APP, 'data']), 'tmp', OUTCOME)
  rmSync(file, { force: true })
  run('xcrun', ['simctl', 'launch', '--terminate-running-process', device, IOS_APP],
    { env: { ...process.env, SIMCTL_CHILD_CODYNC_DEV_SIGN_IN_TICKET: token } })
  return () => existsSync(file) && readFileSync(file, 'utf8').trim()
}

/** The same on Android. */
function signInOnAndroid(device, token) {
  const shell = (args, options) => run(adbPath(), ['-s', device, 'shell', ...args], options)
  shell(['am', 'force-stop', ANDROID_APP])
  shell(['run-as', ANDROID_APP, 'sh', '-c', `'mkdir -p files && rm -f files/${OUTCOME} && cat > files/dev-sign-in-ticket'`], { input: token })
  shell(['am', 'start', '-n', `${ANDROID_APP}/com.codync.android.MainActivity`])
  return () => spawnSync(adbPath(), ['-s', device, 'shell', 'run-as', ANDROID_APP, 'cat', `files/${OUTCOME}`], { encoding: 'utf8' }).stdout.trim()
}

/** The phone to sign in: the one named, else the sandbox's own. */
async function serial(phone, sandbox) {
  try {
    return named ?? await openSerial(phone, sandbox)
  } catch (e) {
    return fail(e.message)
  }
}

if (!flags.ios === !flags.android) fail('Pick one phone: --ios or --android.')
const phone = flags.ios ? phones.ios : phones.android
const problem = phone.problem()
if (problem) fail(problem)
if (statSync(join(root, '.git')).isDirectory() && !flags.name) {
  fail("The main checkout's Codync Dev keeps your own account. Run this from a worktree, or name a sandbox with --name <name>.")
}
const name = sandboxName(flags.name ?? basename(root))
// `npm run dev -- --prune` finds a test account through its sandbox folder, so an account is only made for one.
if (!existsSync(join(homedir(), SANDBOX_PREFIX + name, 'sandbox.json'))) fail(`No sandbox ${name}: start it first with npm run dev.`)
const device = await serial(phone, name)
const account = await mintTicket(name)
if (!account) fail('No Clerk test key: set CODYNC_CLERK_SECRET_KEY in the main checkout\'s .env.development (see docs/guides/dev-app.md).')

const readOutcome = (flags.ios ? signInOnIphone : signInOnAndroid)(device, account.token)
const outcome = await until(readOutcome, { timeout: 120_000, every: 500, what: `The app on ${phone.kind} ${device} saying who is signed in` })
  .catch((e) => fail(`${e.message} Is this worktree's build installed there?`))
if (outcome.toLowerCase() !== account.email.toLowerCase()) fail(`The ${phone.kind} ${device} isn't in ${account.email}. Its app says: ${outcome}`)
console.log(`Signed the ${phone.kind} ${device} into ${account.email} (sandbox ${name}).`)
