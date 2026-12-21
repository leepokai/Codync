import assert from 'node:assert/strict'
import { test } from 'node:test'
import { updateFailure } from './update-failure.ts'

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
