// What a phone needs from maestro-run.mjs, by its kind (docs/guides/test-stack.md#phones-maestro): how Maestro reaches
// that phone and no other, and what an iPhone simulator needs around flows that an Android emulator doesn't. A phone here
// is {kind: 'ios' | 'android', id: its udid or adb serial, device: its name when it is the sandbox's own}.
import { execFile } from 'node:child_process'
import { connect } from 'node:net'
import { promisify } from 'node:util'
import { phones as kinds, runningSerial } from './sandbox-phones.mjs'

/** The iPhone app the flows drive (`appId` in their headers). */
const IOS_APP = 'com.pokai.Codync.ios.dev'
/** iOS's Reduce Motion setting, as `defaults` names it (`simctl ui` has no switch for it). */
const REDUCE_MOTION = ['com.apple.Accessibility', 'ReduceMotionEnabled']
/** Where iOS keeps its answers to "Open in …?": who hands it the link (simctl, which Maestro's `openLink` runs) and the link's scheme, then the app that may have it. */
const LINK_ANSWER = ['com.apple.launchservices.schemeapproval', 'com.apple.CoreSimulator.CoreSimulatorBridge-->codync-dev', IOS_APP]
/** The first port of Maestro's iPhone drivers: below the ones the system hands out, away from the sandboxes' own. */
const DRIVER_PORT = 28_100

const run = promisify(execFile)
const simctl = (...args) => run('xcrun', ['simctl', ...args], { encoding: 'utf8' })

/** The sandbox's running phones of these kinds. */
export function sandboxPhones(sandbox, names) {
  return names.map((kind) => {
    const phone = kinds[kind]
    if (!phone) throw new Error(`No phone ${kind}: --phones takes ${Object.keys(kinds).join(',')}.`)
    return { kind, id: runningSerial(phone, sandbox), device: phone.prefix + sandbox }
  })
}

/** The phone of this udid or adb serial. */
export const phoneOf = (id) => ({ kind: /^[0-9A-F]{8}(-[0-9A-F]{4}){3}-[0-9A-F]{12}$/i.test(id) ? 'ios' : 'android', id })

/** Throws once the sandbox's phone isn't this one any more: it was stopped, or its serial went to another emulator. */
export function mustStillRun({ kind, id, device }) {
  if (device && kinds[kind].serialOf(device) !== id) throw new Error(`"${device}" no longer runs as ${id}: start it again and rerun.`)
}

/** Whether something listens on this computer's `port`. */
const inUse = (port) => new Promise((resolve) => {
  const socket = connect({ host: '127.0.0.1', port })
  socket.once('connect', () => { socket.destroy(); resolve(true) })
  socket.once('error', () => resolve(false))
})

/**
 * What points Maestro at this phone alone: its `--device` and the options with it. `lane` is a number no other run's
 * phone has.
 *
 * iPhone: the simulators share the Mac's network, so each driver gets a port of its own. A driver still there from a
 * killed run is passed over: Maestro would take it for its own and drive that other simulator.
 *
 * Android: straight to the emulator's adb port (its console's plus one), not through the adb server. Maestro lists every
 * phone there first, and while any emulator boots or shuts down that list comes back empty ("Device … was requested, but
 * it is not connected"); one that changed its serial meanwhile, it would replace with whichever phone it finds first.
 */
export async function reach({ kind, id }, lane) {
  if (kind === 'ios') {
    let port = DRIVER_PORT + lane
    while (await inUse(port)) port += 100
    return { device: id, options: ['--driver-host-port', String(port)] }
  }
  const console = id.match(/^emulator-(\d+)$/)?.[1]
  if (!console) return { device: id, options: [] }
  const port = String(Number(console) + 1)
  return { device: `localhost:${port}`, options: ['--host', 'localhost', '--port', port] }
}

/**
 * Answers iOS's "Open in “Codync Dev”?" before the flows open their links, as a tap on Open would (Android doesn't ask).
 * Left to a flow, it can come up after the flow has stopped looking for it, and then covers the screen for every flow
 * after that one too.
 */
export async function answerLinks({ kind, id }) {
  if (kind === 'ios') await simctl('spawn', id, 'defaults', 'write', ...LINK_ANSWER)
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
