#!/usr/bin/env node
// A worktree's own iPhone simulator, `Codync <sandbox name>` (docs/guides/dev-app.md#worktree-sandboxes), with the
// commands of its Android twin (android-emulator.mjs): `node tools/ios-simulator.mjs start [name]` makes it when missing
// (an iPhone 17 on the newest iOS installed), boots it headless and prints its udid; `serial`, `stop` and `delete` do
// what they say. `name` is the sandbox's, by default this worktree's folder name. Never touches another simulator.
import { execFileSync } from 'node:child_process'
import { mustBeOurs, phoneCommand } from './test-phone.mjs'

const MODEL = 'iPhone 17'
/** How long one `xcrun` may take: a boot takes minutes on a busy Mac, and just after one even `simctl list` took over one. */
const PATIENCE = 360_000

function xcrun(args) {
  try {
    return execFileSync('xcrun', args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], timeout: PATIENCE }).trim()
  } catch (e) {
    throw new Error(`xcrun ${args.join(' ')}: ${e.stderr?.trim() || e.message}`)
  }
}

const runs = (device) => device.state !== 'Shutdown'

/** The simulators of this name, the running ones first: simctl allows two of a name. */
const named = (simulator) => Object.values(JSON.parse(xcrun(['simctl', 'list', 'devices', '--json'])).devices).flat()
  .filter((device) => device.name === simulator).sort((a, b) => runs(b) - runs(a))

function startSimulator(simulator, { window = false } = {}) {
  mustBeOurs(iosSimulator, simulator)
  const udid = named(simulator)[0]?.udid ?? xcrun(['simctl', 'create', simulator, MODEL])
  // Boots it unless it runs, and returns once iOS has booted.
  xcrun(['simctl', 'bootstatus', udid, '-b'])
  // Xcode 27 shows simulators in Device Hub; it has no Simulator app any more.
  if (window) execFileSync('open', [`devices://device/open?id=${udid}`])
  return udid
}

/** Shuts down every running simulator of this name; false when none ran. */
function stopSimulator(simulator) {
  mustBeOurs(iosSimulator, simulator)
  const running = named(simulator).filter(runs)
  for (const { udid } of running) xcrun(['simctl', 'shutdown', udid])
  return running.length > 0
}

/** Deletes every simulator of this name, stopped first; false when there was none. */
function deleteSimulator(simulator) {
  mustBeOurs(iosSimulator, simulator)
  stopSimulator(simulator)
  const all = named(simulator)
  for (const { udid } of all) xcrun(['simctl', 'delete', udid])
  return all.length > 0
}

export const iosSimulator = {
  kind: 'iPhone simulator',
  script: 'tools/ios-simulator.mjs',
  prefix: 'Codync ',
  problem() {
    try {
      xcrun(['--find', 'simctl'])
      return null
    } catch {
      return process.platform === 'darwin'
        ? 'The iPhone simulator needs Xcode: xcrun finds no simctl.'
        : 'The iPhone simulator needs a Mac with Xcode. This computer tests on the Android emulator (tools/android-emulator.mjs).'
    }
  },
  exists: (simulator) => named(simulator).length > 0,
  serialOf: (simulator) => named(simulator).find(runs)?.udid ?? null,
  start: startSimulator,
  stop: stopSimulator,
  remove: deleteSimulator,
}

await phoneCommand(iosSimulator, import.meta.url)
