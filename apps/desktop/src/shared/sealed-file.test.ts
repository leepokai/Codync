import assert from 'node:assert/strict'
import path from 'node:path'
import { test } from 'node:test'
import { loadMainModule } from './test-support/main-module.ts'

// The secret files, in memory, and a stand-in for the OS's encryption that can be switched off.
const files = new Map<string, Buffer>()
const missing = () => Promise.reject(Object.assign(new Error('ENOENT'), { code: 'ENOENT' }))
const fs = {
  readFile: async (file: string) => files.get(file) ?? missing(),
  writeFile: async (file: string, data: Buffer) => { files.set(file, Buffer.from(data)) },
  mkdir: async () => {},
  rm: async (file: string) => { files.delete(file) },
}
let available = true
let rotated = false
/** The key the OS's encryption holds: there, refused for this run (a Keychain prompt denied), or absent, so Linux seals as `v10`. */
let key: 'held' | 'refused' | 'shared' = 'held'
const os = { platform: 'darwin' }
const safeStorage = {
  isAsyncEncryptionAvailable: async () => available,
  encryptStringAsync: async (text: string) => {
    if (key === 'refused') throw new Error('Error while encrypting the text provided to safeStorage.encryptStringAsync.')
    if (key === 'shared') return Buffer.from(`v10:${text}`)
    return Buffer.from(`${rotated ? 'v2' : 'v1'}:${text}`)
  },
  decryptStringAsync: async (data: Buffer) => {
    if (key === 'refused') throw new Error('safeStorage.decryptStringAsync is temporarily unavailable. Please try again.')
    const [version, text] = data.toString('utf8').split(':')
    if (text === undefined) throw new Error('not sealed')
    return { result: text, shouldReEncrypt: rotated && version === 'v1' }
  },
}
type SealedFile = typeof import('../main/sealed-file.ts')
const reports: string[] = []
let readSealed: SealedFile['readSealed']
let writeSealed: SealedFile['writeSealed']

/** A new run of the app: what wasn't kept is reported once per run. */
const reset = () => {
  files.clear(); reports.length = 0; available = true; rotated = false; key = 'held'; os.platform = 'darwin'
  const run = loadMainModule<SealedFile>('sealed-file', { 'node:fs': { promises: fs }, 'node:path': path, electron: { safeStorage } }, { Buffer, process: os })
  run.onSecretNotKept((kind, reason) => reports.push(`${kind}:${reason}`))
  ;({ readSealed, writeSealed } = run)
}

test('a secret is kept sealed and read back', async () => {
  reset()
  await writeSealed('/data/session.bin', 'token', 'session')
  assert.equal(files.get('/data/session.bin')?.toString('utf8'), 'v1:token', 'never written in the clear')
  assert.equal(await readSealed('/data/session.bin', 'session'), 'token')
  assert.deepEqual(reports, [])
})

test("without the OS's encryption a secret isn't kept, its old copy goes, and that is reported once", async () => {
  reset()
  files.set('/data/session.bin', Buffer.from('v1:token'))
  available = false
  await writeSealed('/data/session.bin', 'newer', 'session')
  assert.equal(files.has('/data/session.bin'), false, 'no plaintext fallback')
  files.set('/data/session.bin', Buffer.from('token'))
  assert.equal(await readSealed('/data/session.bin', 'session'), null)
  assert.equal(files.has('/data/session.bin'), false)
  assert.deepEqual(reports, ['session:no_encryption'])
})

test('a copy an older version left in the clear is deleted, not trusted', async () => {
  reset()
  files.set('/data/key.bin', Buffer.from('plain-seed'))
  assert.equal(await readSealed('/data/key.bin', 'device_key'), null)
  assert.equal(files.has('/data/key.bin'), false)
  assert.deepEqual(reports, ['device_key:unreadable'])
})

test('a secret sealed with an older key is sealed again with the new one', async () => {
  reset()
  files.set('/data/session.bin', Buffer.from('v1:token'))
  rotated = true
  assert.equal(await readSealed('/data/session.bin', 'session'), 'token')
  assert.equal(files.get('/data/session.bin')?.toString('utf8'), 'v2:token')
})

test("on Linux a secret sealed with the key every install shares isn't kept, nor trusted", async () => {
  reset()
  os.platform = 'linux'
  key = 'shared'
  await writeSealed('/data/session.bin', 'token', 'session')
  assert.equal(files.has('/data/session.bin'), false, 'no secret service: as good as in the clear')
  files.set('/data/session.bin', Buffer.from('v10:token'))
  assert.equal(await readSealed('/data/session.bin', 'session'), null)
  assert.equal(files.has('/data/session.bin'), false)
  assert.deepEqual(reports, ['session:no_encryption'])
})

test("a key the OS refuses for this run keeps nothing new, and leaves the sealed copy for the next run", async () => {
  reset()
  files.set('/data/session.bin', Buffer.from('v1:token'))
  key = 'refused'
  assert.equal(await readSealed('/data/session.bin', 'session'), null)
  assert.equal(files.get('/data/session.bin')?.toString('utf8'), 'v1:token', 'it unseals once the key is back')
  await writeSealed('/data/key.bin', 'seed', 'device_key')
  assert.equal(files.has('/data/key.bin'), false)
  assert.deepEqual(reports, ['session:no_encryption', 'device_key:no_encryption'])
})

test('a session file read failure reports only its category, a missing file reports nothing', async () => {
  reset()
  assert.equal(await readSealed('/data/session.bin', 'session'), null)
  assert.deepEqual(reports, [])
  const read = fs.readFile
  try {
    fs.readFile = async () => { throw Object.assign(new Error('private path'), { code: 'EACCES' }) }
    assert.equal(await readSealed('/data/session.bin', 'session'), null)
    assert.deepEqual(reports, ['session:read_failed'])
  } finally {
    fs.readFile = read
  }
})
