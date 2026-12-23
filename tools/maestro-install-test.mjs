// Checks tools/maestro-install.mjs against a server of its own: node tools/maestro-install-test.mjs
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, utimesSync } from 'node:fs'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { after, afterEach, before, beforeEach, test } from 'node:test'
import { maestroBin, maestroCache } from './maestro-install.mjs'

const { version, sha256 } = JSON.parse(readFileSync(join(import.meta.dirname, 'maestro.json'), 'utf8'))
/** A zip holding maestro/bin/maestro, the shape of the release's. */
const zip = Buffer.from('UEsDBBQAAAAIAAAAIVxcYLDwEQAAAA8AAAATAAAAbWFlc3Ryby9iaW4vbWFlc3Ryb1NW1E/KzNMvzuBKTc7I5wIAUEsBAhQDFAAAAAgAAAAhXFxgsPARAAAADwAAABMAAAAAAAAAAAAAAO2BAAAAAG1hZXN0cm8vYmluL21hZXN0cm9QSwUGAAAAAAEAAQBBAAAAQgAAAAAA', 'base64')
const checksum = createHash('sha256').update(zip).digest('hex')
const skip = process.platform === 'win32' && 'needs unzip'

let asked = 0
/** What the server answers first, in place of the zip. */
let refusals = []
const server = createServer((_request, response) => {
  asked += 1
  const status = refusals.shift()
  if (status) response.writeHead(status).end()
  else response.end(zip)
})
const realHome = process.env.HOME
const url = () => `http://127.0.0.1:${server.address().port}/maestro.zip`
before(() => new Promise((done) => server.listen(0, '127.0.0.1', done)))
after(() => server.close())
beforeEach(() => { asked = 0; refusals = []; process.env.HOME = mkdtempSync(join(tmpdir(), 'maestro-install-')) })
afterEach(() => { rmSync(process.env.HOME, { recursive: true }); process.env.HOME = realHome })

test('the pin is a version and a checksum', () => {
  assert.match(version, /^\d+\.\d+\.\d+$/)
  assert.match(sha256, /^[0-9a-f]{64}$/)
})

test('it is downloaded once, into a folder named after its version', { skip }, async () => {
  const bin = await maestroBin({ url: url(), checksum })
  assert.equal(bin, join(process.env.HOME, '.cache/codync-maestro', version, 'maestro/bin/maestro'))
  assert.match(readFileSync(bin, 'utf8'), /^#!\/bin\/sh/)
  assert.equal(await maestroBin({ url: url(), checksum }), bin)
  assert.equal(asked, 1)
  assert.deepEqual(readdirSync(maestroCache()), [version])
})

test('a server that is busy for a moment is asked again', { skip }, async () => {
  refusals = [504]
  assert.ok(existsSync(await maestroBin({ url: url(), checksum })))
  assert.equal(asked, 2)
})

test("a download that isn't the pinned one installs nothing", { skip }, async () => {
  await assert.rejects(maestroBin({ url: url(), checksum: sha256 }), /not the pinned .*nothing was installed/)
  assert.deepEqual(readdirSync(maestroCache()), [])
})

test('two runs that both miss it end up with one whole copy', { skip }, async () => {
  const [one, two] = await Promise.all([1, 2].map(() => maestroBin({ url: url(), checksum })))
  assert.equal(one, two)
  assert.ok(existsSync(one))
  assert.deepEqual(readdirSync(maestroCache()), [version])
})

test('installing one drops the versions nobody used for a month, and nothing else', { skip }, async () => {
  const long = new Date(Date.now() - 31 * 86_400_000)
  for (const [name, used] of [['1.0.0', long], ['1.1.0', new Date()], ['installing-abc', long], ['queue.db', long]]) {
    mkdirSync(join(maestroCache(), name), { recursive: true })
    utimesSync(join(maestroCache(), name), used, used)
  }
  await maestroBin({ url: url(), checksum })
  assert.deepEqual(readdirSync(maestroCache()).sort(), ['1.1.0', version, 'queue.db'].sort())
})
