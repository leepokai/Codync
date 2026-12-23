// `npm run phone-account -- --ios | --android [<udid or adb serial>] [--name <sandbox>]`: signs the Codync Dev on this
// worktree sandbox's iPhone simulator or Android emulator (or on another one, by its udid or serial) into the sandbox's
// Clerk test account, the one `npm run dev` signs the desktop app into, so a phone and the sandbox share an account. The
// app trades the one-time token only while it is signed out (iOS: the CODYNC_DEV_SIGN_IN_TICKET launch variable;
// Android: a file only adb's run-as can write). The main checkout's Codync Dev keeps your own account: there this needs
// an explicit --name.
import { spawnSync } from 'node:child_process'
import { existsSync, statSync } from 'node:fs'
import { homedir } from 'node:os'
import { basename, dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'
import { mintTicket } from './dev-account.mjs'
import { adbPath } from '../../../tools/android-emulator.mjs'
import { phones, runningSerial } from '../../../tools/sandbox-phones.mjs'
import { SANDBOX_PREFIX, sandboxName } from '../src/shared/dev-sandbox.ts'

const root = resolve(dirname(fileURLToPath(import.meta.url)), '../../..')
const { values: flags, positionals: [named] } = parseArgs({ allowPositionals: true, options: { ios: { type: 'boolean' }, android: { type: 'boolean' }, name: { type: 'string' } } })
const IOS_APP = 'com.pokai.Codync.ios.dev'
const ANDROID_APP = 'com.pokai.Codync.android.dev'

function fail(message) {
  console.error(message)
  process.exit(1)
}

function run(cmd, args, options = {}) {
  const result = spawnSync(cmd, args, { encoding: 'utf8', ...options })
  if (result.status !== 0) fail(`${cmd} ${args.join(' ')} failed: ${(result.stderr || result.stdout || '').trim()}`)
}

/** The phone to sign in: the one named, else the sandbox's own. */
function serial(phone, sandbox) {
  try {
    return named ?? runningSerial(phone, sandbox)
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
const device = serial(phone, name)
const account = await mintTicket(name)
if (!account) fail('No Clerk test key: set CODYNC_CLERK_SECRET_KEY in the main checkout\'s .env.development (see docs/guides/dev-app.md).')

if (flags.ios) {
  run('xcrun', ['simctl', 'launch', '--terminate-running-process', device, IOS_APP],
    { env: { ...process.env, SIMCTL_CHILD_CODYNC_DEV_SIGN_IN_TICKET: account.token } })
} else {
  const shell = (args, options) => run(adbPath(), ['-s', device, 'shell', ...args], options)
  shell(['run-as', ANDROID_APP, 'sh', '-c', "'mkdir -p files && cat > files/dev-sign-in-ticket'"], { input: account.token })
  shell(['am', 'force-stop', ANDROID_APP])
  shell(['am', 'start', '-n', `${ANDROID_APP}/com.codync.android.MainActivity`])
}
console.log(`Signing the ${phone.kind} ${device} into ${account.email} (sandbox ${name}).`)
