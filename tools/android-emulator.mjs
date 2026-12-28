#!/usr/bin/env node
// A worktree's own Android emulator, `codync-<sandbox name>` (docs/guides/dev-app.md#worktree-sandboxes), with the
// commands of its iPhone twin (ios-simulator.mjs): `node tools/android-emulator.mjs start [name]` makes its AVD when
// missing (no copy of a disk: a small config.ini, and the emulator builds the data partition from the system image on its
// first boot), boots it headless and prints its adb serial; `serial`, `stop` and `delete` do what they say. `name` is the
// sandbox's, by default this worktree's folder name. Never touches another AVD (your own `codync_api36`).
//
// On a Mac it starts only with CODYNC_ANDROID_HERE='<why>' (android-here.mjs) and closes by itself: when a flow run on it
// ends (maestro-run.mjs), with the agent that started it, and an hour after its boot at the latest (`--minutes=<n>`).
import { execFileSync, spawn } from 'node:child_process'
import { existsSync, mkdirSync, rmSync, writeFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { androidRefusal, mustBeAllowed } from './android-here.mjs'
import { mustBeOurs, phoneCommand } from './test-phone.mjs'
import { until } from './until.mjs'

/** The host's own CPU runs the emulator natively: Apple Silicon and ARM machines arm64, the others x86_64. */
const [ABI, CPU] = process.arch === 'arm64' ? ['arm64-v8a', 'arm64'] : ['x86_64', 'x86_64']
const SYSTEM_IMAGE = `system-images/android-36/google_apis/${ABI}/`
/** Pixel 7, API 36 Google APIs, a hardware keyboard for the instrumented suite; the memory and cores the CI emulators have. */
const CONFIG = {
  'avd.ini.encoding': 'UTF-8', 'PlayStore.enabled': 'no', 'abi.type': ABI, 'hw.cpu.arch': CPU, 'hw.cpu.ncore': '4',
  'hw.ramSize': '3G', 'vm.heapSize': '228M', 'disk.dataPartition.size': '10G', 'hw.device.manufacturer': 'Google',
  'hw.device.name': 'pixel_7', 'hw.lcd.width': '1080', 'hw.lcd.height': '2400', 'hw.lcd.density': '420', 'hw.keyboard': 'yes',
  'hw.gpu.enabled': 'yes', 'hw.gpu.mode': 'auto', 'hw.camera.back': 'none', 'hw.camera.front': 'none', 'hw.audioInput': 'no',
  'hw.audioOutput': 'no', 'tag.id': 'google_apis', 'tag.ids': 'google_apis', 'image.sysdir.1': SYSTEM_IMAGE,
}

const sdk = () => process.env.ANDROID_HOME || process.env.ANDROID_SDK_ROOT || join(homedir(), process.platform === 'darwin' ? 'Library/Android/sdk' : 'Android/Sdk')
const avdHome = () => process.env.ANDROID_AVD_HOME || join(homedir(), '.android/avd')
const tool = (...parts) => join(sdk(), ...parts)
/** This computer's adb: the SDK's, else the one on the PATH. */
export const adbPath = () => (existsSync(tool('platform-tools', 'adb')) ? tool('platform-tools', 'adb') : 'adb')

const checkedAdb = (...args) => execFileSync(adbPath(), args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'], timeout: 10_000 }).trim()

function adb(...args) {
  try {
    return checkedAdb(...args)
  } catch {
    return ''
  }
}

/** The serials of every running emulator. */
const emulators = (query = adb) => query('devices').split('\n').slice(1).map((l) => l.split('\t')[0]).filter((s) => s.startsWith('emulator-'))

const runningName = (serial, query = adb) => query('-s', serial, 'emu', 'avd', 'name').split('\n')[0].trim()

/** The adb serial of the running emulator of this AVD, else null (`adb emu avd name` asks each emulator). */
function serialOf(avd, query = adb) {
  const serials = emulators(query)
  return serials.find((s) => runningName(s, query) === avd) ?? null
}

const avdExists = (avd) => existsSync(join(avdHome(), `${avd}.ini`))

function createAvd(avd) {
  if (!existsSync(tool(SYSTEM_IMAGE))) throw new Error(`Missing ${tool(SYSTEM_IMAGE)}: install it with sdkmanager "system-images;android-36;google_apis;${ABI}".`)
  const dir = join(avdHome(), `${avd}.avd`)
  mkdirSync(dir, { recursive: true })
  const config = { ...CONFIG, 'avd.name': avd, AvdId: avd }
  writeFileSync(join(dir, 'config.ini'), Object.entries(config).map(([k, v]) => `${k}=${v}`).join('\n') + '\n')
  writeFileSync(join(avdHome(), `${avd}.ini`), `avd.ini.encoding=UTF-8\npath=${dir}\npath.rel=avd/${avd}.avd\ntarget=android-36\n`)
}

/** Stops the AVD's emulator and waits until adb no longer lists it; false when it wasn't running, throws when it won't stop. */
async function stopAvd(avd) {
  mustBeOurs(androidEmulator, avd)
  const serial = serialOf(avd, avdExists(avd) ? checkedAdb : adb)
  if (!serial) return false
  if (runningName(serial) !== avd) throw new Error(`${serial} changed before shutdown.`)
  checkedAdb('-s', serial, 'emu', 'kill')
  await until(() => !emulators(checkedAdb).includes(serial), { timeout: 30_000, every: 500, what: `${avd} (${serial}) stopping after emu kill` })
  return true
}

/** Stops the AVD if it runs and deletes it; true when it existed. Only an AVD of ours: another is never named. */
async function deleteAvd(avd) {
  mustBeOurs(androidEmulator, avd)
  await stopAvd(avd)
  const existed = avdExists(avd)
  rmSync(join(avdHome(), `${avd}.avd`), { recursive: true, force: true })
  rmSync(join(avdHome(), `${avd}.ini`), { force: true })
  return existed
}

/** How long an emulator stays up on a Mac, in minutes, unless its start said otherwise. */
const MAC_MINUTES = 60

/**
 * Runs the emulator for `minutes` at most, as its parent: this process ends with it, and asked to end (the agent that
 * started it is gone, so what it left is stopped) it stops the emulator first.
 */
async function keep(avd, minutes, args) {
  mustBeOurs(androidEmulator, avd)
  const child = spawn(tool('emulator', 'emulator'), args, { stdio: 'ignore' })
  const close = () => stopAvd(avd).catch(() => false).then((stopped) => stopped || child.kill())
  // sleep-ok: how long an emulator may stay up on a Mac; it ends with the emulator.
  const limit = setTimeout(close, minutes * 60_000)
  for (const name of ['SIGTERM', 'SIGHUP', 'SIGINT']) process.once(name, close)
  await new Promise((ended) => { child.once('exit', ended); child.once('error', ended) })
  clearTimeout(limit)
}

/** Boots the AVD headless (made first when missing) and returns its serial once Android has booted. */
async function startAvd(avd, { window = false, minutes = MAC_MINUTES } = {}) {
  mustBeOurs(androidEmulator, avd)
  let serial = serialOf(avd)
  if (!serial) {
    mustBeAllowed('The Android emulator')
    const fresh = !avdExists(avd)
    if (fresh) createAvd(avd)
    // ponytail: the emulator picks the first free console port itself; a shared snapshot isn't kept, every boot is cold (~1.5 min).
    const args = ['-avd', avd, ...(window ? [] : ['-no-window']), '-no-snapshot', '-no-audio', '-no-boot-anim', '-gpu', 'swangle_indirect', '-camera-back', 'none', '-camera-front', 'none', ...(fresh ? ['-wipe-data'] : [])]
    const [program, ...rest] = process.platform === 'darwin' ? [process.execPath, fileURLToPath(import.meta.url), 'keep', avd, String(minutes), ...args] : [tool('emulator', 'emulator'), ...args]
    spawn(program, rest, { detached: true, stdio: 'ignore' }).unref()
    serial = await until(() => serialOf(avd), { timeout: 120_000, every: 1000, what: `${avd} in adb devices` })
  }
  await until(() => adb('-s', serial, 'shell', 'getprop', 'sys.boot_completed') === '1', { timeout: 240_000, every: 1000, what: `${avd} (${serial}) finishing its boot` })
  return serial
}

export const androidEmulator = {
  kind: 'Android emulator',
  script: 'tools/android-emulator.mjs',
  usage: ' [--minutes=<n>]',
  prefix: 'codync-',
  problem: () => null,
  refusal: () => androidRefusal('The Android emulator'),
  exists: avdExists,
  serialOf,
  start: startAvd,
  stop: stopAvd,
  remove: deleteAvd,
}

if (process.argv[1] === fileURLToPath(import.meta.url) && process.argv[2] === 'keep') await keep(process.argv[3], Number(process.argv[4]), process.argv.slice(5))
else await phoneCommand(androidEmulator, import.meta.url)
