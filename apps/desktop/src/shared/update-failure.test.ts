import assert from 'node:assert/strict'
import { test } from 'node:test'
import { installerFailure, updateFailure } from './update-failure.ts'

const failure = (message: string, code?: string) => Object.assign(new Error(message), code ? { code } : {})

test('an update failure is reported as its category, never its message', () => {
  assert.equal(updateFailure(failure('getaddrinfo ENOTFOUND github.com', 'ENOTFOUND')), 'network')
  assert.equal(updateFailure(failure('net::ERR_INTERNET_DISCONNECTED')), 'network')
  assert.equal(updateFailure(failure('Cannot update while running on a read-only volume. The application is on a read-only volume.')), 'read_only')
  assert.equal(updateFailure(failure("EACCES: permission denied, open '/Applications/Codync.app'", 'EACCES')), 'permission')
  assert.equal(updateFailure(failure('ENOSPC: no space left on device', 'ENOSPC')), 'disk_full')
  assert.equal(updateFailure(failure('New version is not signed by the application owner', 'ERR_UPDATER_INVALID_SIGNATURE')), 'signature')
  assert.equal(updateFailure(failure('Cannot find latest-mac.yml', 'ERR_UPDATER_LATEST_VERSION_NOT_FOUND')), 'feed')
  assert.equal(updateFailure('something else'), 'other')
})

test("why macOS's installer gave up comes from the last failure it logged since it was asked, in any language", () => {
  const asked = Date.parse('2026-12-31T21:31:00')
  const line = (time: string, text: string) => `2026-12-31 ${time} ShipIt[5463:14075] ${text}\n`
  const failed = (domain: string, code: number, text = 'x', more = '') => line('21:31:09.401', `Installation error: Error Domain=${domain} Code=${code} "${text}" UserInfo={${more}}`)
  const began = line('21:31:04.741', 'Beginning installation')
  const denied = failed('NSPOSIXErrorDomain', 13, '\u8a31\u53ef\u6b0a\u906d\u62d2')
  assert.equal(installerFailure(began + denied + line('21:31:09.401', 'ShipIt quitting'), asked), 'permission')
  // The same three reasons, as the system's calls and as macOS's own libraries number them.
  for (const [domain, code, reason] of [
    ['NSPOSIXErrorDomain', 1, 'permission'],
    ['NSCocoaErrorDomain', 513, 'permission'],
    ['NSPOSIXErrorDomain', 28, 'disk_full'],
    ['NSCocoaErrorDomain', 640, 'disk_full'],
    ['NSPOSIXErrorDomain', 30, 'read_only'],
    ['NSCocoaErrorDomain', 642, 'read_only'],
  ] as const) assert.equal(installerFailure(failed(domain, code), asked), reason, `${domain} ${code}`)
  assert.equal(installerFailure(failed('SQRLCodeSignatureErrorDomain', -1), asked), 'signature')
  assert.equal(installerFailure(failed('SQRLInstallerErrorDomain', -1, 'x', 'NSUnderlyingError=0x1 {Error Domain=NSPOSIXErrorDomain Code=28 "x"}'), asked), 'disk_full', 'the error behind it')
  assert.equal(installerFailure(line('21:31:09.401', 'Installation cancelled: Error Domain=SQRLInstallerErrorDomain Code=-9 "App Still Running Error"'), asked), 'app_running')
  assert.equal(installerFailure(failed('NSPOSIXErrorDomain', 66), asked), 'other')
  assert.equal(installerFailure(denied + failed('SQRLInstallerErrorDomain', -9), asked), 'app_running', 'the last one')
  assert.equal(installerFailure(began, asked), 'interrupted', 'a shutdown stopped it halfway')
  assert.equal(installerFailure(began + line('21:31:09.401', 'Installation completed successfully'), asked), 'other', 'in place, and yet the old version opened')
  assert.equal(installerFailure(denied, asked + 60_000), 'not_run', 'an earlier install')
  assert.equal(installerFailure('', asked), 'not_run')
  assert.equal(installerFailure('2026-12-31 21:31:09.401 launchd[1:1] x\n', asked), 'not_run', 'a line the installer did not write')
})
