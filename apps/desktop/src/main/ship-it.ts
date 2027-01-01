import { execFile, execFileSync, spawn } from 'node:child_process'
import { closeSync, existsSync, fstatSync, openSync, readSync } from 'node:fs'
import { homedir } from 'node:os'
import { join } from 'node:path'
import { installerFailure, type AppUpdateError } from '../shared/update-failure'
import { identity } from './environment'

// macOS's installer (Squirrel's ShipIt): the launchd job that puts a release in the app's place once the app has
// quit, and the files it leaves in Caches.
const isMac = process.platform === 'darwin'
const shipIt = `${identity.appId}.ShipIt`
const shipItFile = (name: string) => join(homedir(), 'Library/Caches', shipIt, name)

export function shipItRunning() {
  if (!isMac) return false
  try {
    return execFileSync('/bin/launchctl', ['list', shipIt], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).includes('"PID" =')
  } catch {
    // Not submitted.
    return false
  }
}

/** A detached wait (two minutes at most) for the installer job to stop, then `open` of the app's `bundle`. */
export function reopenAfterInstall(bundle: string) {
  const script = 'for _ in $(seq 120); do /bin/launchctl list "$0" 2>/dev/null | grep -q \'"PID" =\' || break; sleep 1; done; exec /usr/bin/open "$1"'
  spawn('/bin/sh', ['-c', script, shipIt, bundle], { detached: true, stdio: 'ignore' }).unref()
}

/**
 * The job restarts every 2 s until it exits cleanly, so once its update request is gone (a cleaned
 * Caches folder) it fails forever and its log grows without bound. An idle job without a request
 * can't install anything: remove it.
 */
export function removeStuckShipIt() {
  if (!isMac) return
  if (existsSync(shipItFile('ShipItState.plist'))) return
  execFile('/bin/launchctl', ['list', shipIt], (error, stdout) => {
    // Not submitted, or running right now (the next check finds it idle).
    if (error || stdout.includes('"PID" =')) return
    execFile('/bin/launchctl', ['remove', shipIt], () => {})
  })
}

/** Why the installer asked at `at` didn't put the release in place, by its own log. Only macOS's keeps one. */
export function swapFailure(at: number): AppUpdateError {
  if (!isMac) return 'other'
  const file = shipItFile('ShipIt_stderr.log')
  if (!existsSync(file)) return 'not_run'
  // The end is enough: an installer that failed for a long time leaves a big one.
  const log = openSync(file, 'r')
  try {
    const { size } = fstatSync(log)
    const tail = Buffer.alloc(Math.min(size, 64 * 1024))
    readSync(log, tail, 0, tail.length, size - tail.length)
    return installerFailure(tail.toString('utf8'), at)
  } finally {
    closeSync(log)
  }
}
