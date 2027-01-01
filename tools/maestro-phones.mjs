// What a phone needs from maestro-run.mjs, by its kind (docs/guides/test-stack/maestro.md): how Maestro reaches
// that phone and no other, and what an iPhone simulator needs around flows that an Android emulator doesn't. A phone here
// is {kind: 'ios' | 'android', id: its udid or adb serial, device: its name when it is the sandbox's own}.
import { execFile } from 'node:child_process'
import { connect } from 'node:net'
import { promisify } from 'node:util'
import { adbPath } from './android-emulator.mjs'
import { phones as kinds, serialToOpen } from './sandbox-phones.mjs'
import { UDID } from './simulator-places.mjs'
import { boot } from './test-phone.mjs'
import { until } from './until.mjs'

/** The iPhone app the flows drive (`appId` in their headers). */
const IOS_APP = 'com.pokai.Codync.ios.dev'
/** iOS's Reduce Motion setting, as `defaults` names it (`simctl ui` has no switch for it). */
const REDUCE_MOTION = ['com.apple.Accessibility', 'ReduceMotionEnabled']
/** Where iOS keeps its answers to "Open in …?": who hands it the link (simctl, which Maestro's `openLink` runs) and the link's scheme, then the app that may have it. */
const LINK_ANSWER = ['com.apple.launchservices.schemeapproval', 'com.apple.CoreSimulator.CoreSimulatorBridge-->codync-dev', IOS_APP]
/** Where iOS keeps that it has shown how to type by sliding, which it does once per simulator. */
const TYPING_TIP_SHOWN = ['com.apple.keyboard.preferences', 'DidShowContinuousPathIntroduction', '-bool', 'true']
/** The first port of Maestro's simulator and emulator drivers: below the ones the system hands out, away from the sandboxes' own. */
export const DRIVER_PORT = 28_100

const run = promisify(execFile)
const simctl = (...args) => run('xcrun', ['simctl', ...args], { encoding: 'utf8' })

/** The sandbox's phones of these kinds: an Android runs, an iPhone may be shut down until `openPhones`. */
export function sandboxPhones(sandbox, names) {
  return names.map((kind) => {
    const phone = kinds[kind]
    if (!phone) throw new Error(`No phone ${kind}: --phones takes ${Object.keys(kinds).join(',')}.`)
    return { kind, id: serialToOpen(phone, sandbox), device: phone.prefix + sandbox }
  })
}

/** The phone of this udid or adb serial; an iPhone with its name when it is a worktree's own. */
export function phoneOf(id) {
  if (!UDID.test(id)) return { kind: 'android', id }
  return { kind: 'ios', id, device: kinds.ios.problem() ? undefined : kinds.ios.deviceOf(id) }
}

/** Opens the iPhones that were shut down since nobody used them. Only once the run has its turn: an open one holds gigabytes while its run waits. */
export async function openPhones(phones) {
  for (const { kind, device } of phones) if (device && kinds[kind].reopens?.(device)) await boot(kinds[kind], device)
}

/** Throws once the sandbox's phone isn't this one any more: it was stopped, or its serial went to another emulator. */
export function mustStillRun({ kind, id, device }) {
  if (device && kinds[kind].serialOf(device) !== id) throw new Error(`"${device}" no longer runs as ${id}: start it again and rerun.`)
}

/**
 * Closes the emulators this flow run was allowed (android-here.mjs): each holds gigabytes until someone does. They keep
 * their app and data. The iPhone's simulator is shut down once nobody has used it for a while, counted from now. A phone
 * someone plugged in stays as it is; so does CI's, which the job closes.
 */
export async function closeAfterWalk(phones) {
  if (process.env.CI) return
  for (const { kind, id, device } of phones.filter((phone) => phone.device)) {
    if (kind === 'ios') kinds.ios.used(id, device, true)
    else if (await kinds.android.stop(device)) console.log(`\n== Closed the Android emulator ${device}: it runs for one walk`)
  }
}

/** Whether something listens on this computer's `port`. */
const inUse = (port) => new Promise((resolve) => {
  const socket = connect({ host: '127.0.0.1', port })
  socket.once('connect', () => { socket.destroy(); resolve(true) })
  socket.once('error', () => resolve(false))
})

/** How long an Android phone may stay out of adb's reach: a cold boot on a busy computer takes minutes. */
const ADB_REACH = 300_000

/**
 * Waits until the adb server reaches every Android phone it lists. Maestro asks each of them before it starts on its own,
 * and finds none at all while one is `offline` (an emulator that boots or shuts down) or `unauthorized`.
 */
async function adbReachesAll(signal) {
  let silent = []
  await until(async () => {
    signal.throwIfAborted()
    const { stdout } = await run(adbPath(), ['devices'], { encoding: 'utf8' })
    silent = stdout.split('\n').slice(1).filter((line) => /\t(?!device$)/.test(line.trim())).map((line) => line.trim().replace('\t', ' '))
    return !silent.length
  }, { timeout: ADB_REACH, every: 500 }).catch((error) => {
    throw silent.length && !signal.aborted ? new Error(`adb doesn't reach ${silent.join(', ')}, and Maestro finds no phone at all until it does: stop or unplug that one.`) : error
  })
}

/**
 * The TCP ports in use inside an emulator, sockets still in TIME_WAIT included. None once adb has lost it since it was
 * listed (another emulator boots or shuts down): Maestro doesn't find it then either, and is started again.
 */
async function portsInside(id, signal) {
  const { stdout } = await run(adbPath(), ['-s', id, 'shell', 'netstat', '-ant'], { signal }).catch((error) => {
    signal.throwIfAborted()
    console.error(`Maestro's port is only checked on this computer, not inside ${id}: ${error.message.trim()}`)
    return { stdout: '' }
  })
  return new Set([...stdout.matchAll(/^tcp6?\s+\d+\s+\d+\s+\S+:(\d+)\s/gm)].map(([, port]) => Number(port)))
}

/** The option for a driver port of `lane`'s own, which nothing on this computer uses and which isn't among `taken`. */
async function driverPort(lane, taken = new Set()) {
  let port = DRIVER_PORT + lane
  while (taken.has(port) || await inUse(port)) port += 100
  return ['--driver-host-port', String(port)]
}

/**
 * What points Maestro at this phone alone: the options beside its `--device`. `lane` is a number no other run's
 * phone has.
 *
 * iPhone: the simulators share the Mac's network, so each driver gets a port of its own. A driver still there from a
 * killed run is passed over: Maestro would take it for its own and drive that other simulator.
 *
 * Android: through the adb server, once that reaches every phone it lists. The emulator's own adb port would pass that
 * list over, but the emulator drops a connection there in the middle of a large file, and Maestro reads the whole app off
 * the phone each time it opens it (2026-12-23). With `--host`, a phone that isn't listed ends Maestro at once; without it,
 * Maestro takes whichever phone it finds first.
 */
export async function reach({ kind, id }, lane, signal) {
  if (kind === 'ios') return driverPort(lane)
  await adbReachesAll(signal)
  const host = ['--host', 'localhost']
  // A plugged-in phone keeps the port Maestro picks.
  if (!id.startsWith('emulator-')) return host
  // Maestro 2.14 picks a free port on the computer but binds that same number inside Android.
  return [...host, ...await driverPort(lane, await portsInside(id, signal))]
}

/**
 * Answers what iOS would ask or show over the flows (Android has neither), as a person's tap would.
 * - "Open in “Codync Dev”?", before the flows open their links. Left to a flow, it can come up after the flow has stopped
 *   looking for it, and then covers the screen for every flow after that one too.
 * - "Speed up your typing by sliding your finger …", which takes the keyboard's place the first time a new simulator is
 *   typed on, so no key was there for the flow that typed first (cloud-assistants on GitHub's Mac, 2026-12-25).
 */
export async function answerSystem({ kind, id }) {
  if (kind !== 'ios') return
  await simctl('spawn', id, 'defaults', 'write', ...LINK_ANSWER)
  await simctl('spawn', id, 'defaults', 'write', ...TYPING_TIP_SHOWN)
}

/** Boots the simulator again after Maestro's driver went away (an emulator is left as it is). */
export async function bootAgain({ kind, id }) {
  if (kind !== 'ios') return
  console.log(`\n== Maestro's driver is gone: booting simulator ${id} again`)
  await simctl('shutdown', id).catch((error) => console.error(error.message))
  await simctl('bootstatus', id, '-b').catch((error) => console.error(error.message))
}

/** The `defaults` arguments that put iOS's Reduce Motion back to `before`, what `defaults read` printed (null: never set). */
export function reduceMotionBack(before) {
  return before === null ? ['delete', ...REDUCE_MOTION] : ['write', ...REDUCE_MOTION, '-bool', before.trim() === '1' ? 'true' : 'false']
}

/**
 * Readies the phone for flows that clear the app's state; resolves to what undoes it.
 *
 * iPhone: its Keychain is emptied. Clearing an app's state reinstalls it, and iOS keeps an app's Keychain across a
 * reinstall, so a simulator signed in before came back signed in ("Connect a computer" in place of the welcome). The app
 * is stopped first, so a running one can't write its session back. And Reduce Motion goes on: these flows sit on the
 * welcome screen, whose bots never stop moving, and without a GPU (CI's macOS runners) drawing them took the whole
 * machine, and one look at that screen up to three minutes (sign-in-cancel, 2026-12-16). Apps read it at launch.
 *
 * Android: nothing. Its clear takes the sign-in with it.
 */
export async function readyToClear({ kind, id }) {
  if (kind !== 'ios') return () => {}
  console.log(`\n== Emptying simulator ${id}'s Keychain, so the cleared app starts signed out`)
  // It may not be running.
  await simctl('terminate', id, IOS_APP).catch(() => {})
  await simctl('keychain', id, 'reset')
  const defaults = (...args) => simctl('spawn', id, 'defaults', ...args)
  // `defaults read` fails on a setting that was never set.
  const before = await defaults('read', ...REDUCE_MOTION).then(({ stdout }) => stdout, () => null)
  await defaults('write', ...REDUCE_MOTION, '-bool', 'true')
  return () => defaults(...reduceMotionBack(before))
}
