#!/usr/bin/env node
// A worktree's own Android emulator, `codync-<sandbox name>` (docs/guides/dev-app.md#worktree-sandboxes), the phone twin
// of the iPhone simulator `Codync <name>`: `node tools/android-emulator.mjs start [name]` makes its AVD when missing
// (no copy of a disk: a small config.ini, and the emulator builds the data partition from the system image on its first
// boot), boots it headless and prints its adb serial; `serial`, `stop` and `delete` do what they say. `name` is the
// sandbox's, by default this worktree's folder name. Never touches another AVD (your own `codync_api36`).
import { execFileSync, spawn } from 'node:child_process'
import { existsSync, mkdirSync, rmSync, writeFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { basename, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

export const AVD_PREFIX = 'codync-'
const SYSTEM_IMAGE = 'system-images/android-36/google_apis/arm64-v8a/'
/** Pixel 7, API 36 Google APIs, a hardware keyboard for the instrumented suite; the memory and cores the CI emulators have. */
const CONFIG = {
  'avd.ini.encoding': 'UTF-8', 'PlayStore.enabled': 'no', 'abi.type': 'arm64-v8a', 'hw.cpu.arch': 'arm64', 'hw.cpu.ncore': '4',
  'hw.ramSize': '3G', 'vm.heapSize': '228M', 'disk.dataPartition.size': '10G', 'hw.device.manufacturer': 'Google',
  'hw.device.name': 'pixel_7', 'hw.lcd.width': '1080', 'hw.lcd.height': '2400', 'hw.lcd.density': '420', 'hw.keyboard': 'yes',
  'hw.gpu.enabled': 'yes', 'hw.gpu.mode': 'auto', 'hw.camera.back': 'none', 'hw.camera.front': 'none', 'hw.audioInput': 'no',
  'hw.audioOutput': 'no', 'tag.id': 'google_apis', 'tag.ids': 'google_apis', 'image.sysdir.1': SYSTEM_IMAGE,
}

export const avdName = (sandbox) => AVD_PREFIX + sandbox
const sdk = () => process.env.ANDROID_HOME || process.env.ANDROID_SDK_ROOT || join(homedir(), process.platform === 'darwin' ? 'Library/Android/sdk' : 'Android/Sdk')
const avdHome = () => process.env.ANDROID_AVD_HOME || join(homedir(), '.android/avd')
const tool = (...parts) => join(sdk(), ...parts)
const adbPath = () => (existsSync(tool('platform-tools', 'adb')) ? tool('platform-tools', 'adb') : 'adb')

function adb(...args) {
  try {
    return execFileSync(adbPath(), args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim()
  } catch {
    return ''
  }
}

/** The adb serial of the running emulator of this AVD, else null (`adb emu avd name` asks each emulator). */
export function serialOf(avd) {
  const serials = adb('devices').split('\n').slice(1).map((l) => l.split('\t')[0]).filter((s) => s.startsWith('emulator-'))
  return serials.find((s) => adb('-s', s, 'emu', 'avd', 'name').split('\n')[0].trim() === avd) ?? null
}

export const avdExists = (avd) => existsSync(join(avdHome(), `${avd}.ini`))

export function createAvd(avd) {
  if (!existsSync(tool(SYSTEM_IMAGE))) throw new Error(`Missing ${tool(SYSTEM_IMAGE)}: install it with sdkmanager "system-images;android-36;google_apis;arm64-v8a".`)
  const dir = join(avdHome(), `${avd}.avd`)
  mkdirSync(dir, { recursive: true })
  const config = { ...CONFIG, 'avd.name': avd, AvdId: avd }
  writeFileSync(join(dir, 'config.ini'), Object.entries(config).map(([k, v]) => `${k}=${v}`).join('\n') + '\n')
  writeFileSync(join(avdHome(), `${avd}.ini`), `avd.ini.encoding=UTF-8\npath=${dir}\npath.rel=avd/${avd}.avd\ntarget=android-36\n`)
}

export function stopAvd(avd) {
  const serial = serialOf(avd)
  if (serial) adb('-s', serial, 'emu', 'kill')
  return serial !== null
}

/** Stops the AVD if it runs and deletes it; true when it existed. Only an AVD of ours: another is never named. */
export function deleteAvd(avd) {
  if (!avd.startsWith(AVD_PREFIX)) throw new Error(`${avd} isn't a worktree emulator (${AVD_PREFIX}<name>).`)
  stopAvd(avd)
  const existed = avdExists(avd)
  rmSync(join(avdHome(), `${avd}.avd`), { recursive: true, force: true })
  rmSync(join(avdHome(), `${avd}.ini`), { force: true })
  return existed
}

/** Boots the AVD headless (made first when missing) and returns its serial once Android has booted. */
export async function startAvd(avd, { window = false } = {}) {
  let serial = serialOf(avd)
  if (!serial) {
    const fresh = !avdExists(avd)
    if (fresh) createAvd(avd)
    // ponytail: the emulator picks the first free console port itself; a shared snapshot isn't kept, every boot is cold (~1.5 min).
    const args = ['-avd', avd, ...(window ? [] : ['-no-window']), '-no-snapshot', '-no-audio', '-no-boot-anim', '-gpu', 'swangle_indirect', '-camera-back', 'none', '-camera-front', 'none', ...(fresh ? ['-wipe-data'] : [])]
    spawn(tool('emulator', 'emulator'), args, { detached: true, stdio: 'ignore' }).unref()
    for (let i = 0; i < 60 && !(serial = serialOf(avd)); i++) await new Promise((r) => setTimeout(r, 2000))
    if (!serial) throw new Error(`${avd} didn't show up in adb devices within 2 minutes.`)
  }
  for (let i = 0; i < 120; i++) {
    if (adb('-s', serial, 'shell', 'getprop', 'sys.boot_completed') === '1') return serial
    await new Promise((r) => setTimeout(r, 2000))
  }
  throw new Error(`${avd} (${serial}) didn't finish booting within 4 minutes.`)
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [command, given] = process.argv.slice(2)
  const avd = avdName(given ?? basename(resolve(fileURLToPath(import.meta.url), '../..')).replace(/[^A-Za-z0-9._-]+/g, '-'))
  try {
    if (command === 'start') console.log(await startAvd(avd, { window: process.argv.includes('--window') }))
    else if (command === 'serial') console.log(serialOf(avd) ?? '')
    else if (command === 'stop') console.log(stopAvd(avd) ? `stopped ${avd}` : `${avd} isn't running`)
    else if (command === 'delete') console.log(deleteAvd(avd) ? `deleted ${avd}` : `no ${avd}`)
    else throw new Error('Usage: node tools/android-emulator.mjs start|serial|stop|delete [sandbox name] [--window]')
  } catch (e) {
    console.error(e.message)
    process.exit(1)
  }
}
