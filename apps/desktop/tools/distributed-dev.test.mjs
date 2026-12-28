import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { generateKeyPairSync } from 'node:crypto'
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { pathToFileURL } from 'node:url'

test('only the universal distribution package opts into Dev updates', () => {
  const config = JSON.parse(execFileSync(process.execPath, ['-p', "JSON.stringify(require('./tools/distributed-dev.cjs'))"], {
    env: { ...process.env, GITHUB_RUN_ID: '4321', GITHUB_RUN_NUMBER: '72', GITHUB_RUN_ATTEMPT: '2' },
  }))
  assert.equal(config.appId, 'com.pokai.Codync.dev')
  assert.equal(config.mac.bundleVersion, '72.2')
  assert.equal(config.extraMetadata.version, config.mac.bundleShortVersion + '-dev.4321.2')
  assert.equal(config.mac.target[0].arch, 'universal')
  assert.equal(config.publish, null)
  assert.equal(config.mac.timestamp, undefined)
  assert.equal(config.forceCodeSigning, true)
})

test('only complete, signed, newer uploads advance the Mac feed', { skip: process.platform === 'win32' && 'uses a POSIX AWS stub' }, async () => {
  const cwd = mkdtempSync(join(process.env.CODYNC_TEST_HOME ?? tmpdir(), 'mac-publish-'))
  const { publicKey, privateKey } = generateKeyPairSync('ed25519')
  const source = readFileSync('src/shared/mac-release.ts', 'utf8')
  const parser = join(cwd, 'mac-release.ts')
  writeFileSync(parser, source.replace(/macPublicKey = '[^']+'/, "macPublicKey = '" + publicKey.export({ format: 'jwk' }).x + "'"))
  const { readMacRelease } = await import(pathToFileURL(parser).href)
  const publisher = readFileSync('../../tools/publish-dev-mac.mjs', 'utf8')
  writeFileSync(join(cwd, 'publish.mjs'), publisher.replace('../apps/desktop/src/shared/mac-release.ts', './mac-release.ts'))
  mkdirSync(join(cwd, 'apps/desktop'), { recursive: true })
  writeFileSync(join(cwd, 'apps/desktop/package.json'), '{"version":"2.67.0"}')
  for (const ext of ['zip', 'dmg']) writeFileSync(join(cwd, 'Codync-Dev.' + ext), 'binary')
  // No real AWS command, credentials or network in this test.
  writeFileSync(join(cwd, 'aws'), `#!${process.execPath}
const fs = require('node:fs')
const args = process.argv.slice(2)
const param = name => args[args.indexOf(name) + 1]
const key = param('--key')
const tip = 'macos/latest.json'
if (param('--bucket') !== 'codync-releases-dev' || process.env.DEV_MAC_UPDATE_SIGNING_KEY) process.exit(1)
let data = {}
switch (args[1]) {
  case 'list-objects-v2': if (fs.existsSync(tip)) data.Contents = [{ Key: tip, ETag: 'prev' }]; break
  case 'get-object': fs.copyFileSync(key, args.at(-1)); break
  case 'head-object': data.ContentLength = fs.statSync(key).size; break
  case 'put-object':
    if (!key.startsWith('macos/') || (key.endsWith('.zip') && process.env.FAIL_UPLOAD)) process.exit(1)
    if (fs.existsSync(key) ? param('--if-match') !== 'prev' : param('--if-none-match') !== '*') process.exit(1)
    fs.mkdirSync(require('node:path').dirname(key), { recursive: true })
    fs.copyFileSync(param('--body'), key)
    break
  default: process.exit(1)
}
console.log(JSON.stringify(data))
`, { mode: 0o700 })
  const publish = (attempt, fail = '') => execFileSync(process.execPath, ['--experimental-strip-types', 'publish.mjs'], {
    cwd, stdio: 'pipe', env: {
      PATH: cwd, GITHUB_RUN_ID: '222', GITHUB_RUN_ATTEMPT: String(attempt), FAIL_UPLOAD: fail,
      DEV_MAC_UPDATE_SIGNING_KEY: privateKey.export({ type: 'pkcs8', format: 'pem' }),
    },
  })
  const tip = () => readMacRelease(readFileSync(join(cwd, 'macos/latest.json'), 'utf8'))
  publish(1)
  assert.throws(() => publish(2, 'yes'))
  assert.equal((await tip()).version, '2.67.0-dev.222.1')
  publish(3)
  publish(4)
  publish(10)
  assert.throws(() => publish(5), /stale Mac build/)
  assert.deepEqual((await tip()).previous, ['2.67.0-dev.222.4', '2.67.0-dev.222.3'])
})
