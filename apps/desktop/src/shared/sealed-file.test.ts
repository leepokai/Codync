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
const safeStorage = {
  isAsyncEncryptionAvailable: async () => available,
  encryptStringAsync: async (text: string) => Buffer.from(`${rotated ? 'v2' : 'v1'}:${text}`),
  decryptStringAsync: async (data: Buffer) => {
    const [version, text] = data.toString('utf8').split(':')
    if (text === undefined) throw new Error('not sealed')
    return { result: text, shouldReEncrypt: rotated && version === 'v1' }
  },
}
const { readSealed, writeSealed, onSecretNotKept } = loadMainModule<typeof import('../main/sealed-file.ts')>(
  'sealed-file', { 'node:fs': { promises: fs }, 'node:path': path, electron: { safeStorage } }, { Buffer },
)
const reports: string[] = []
onSecretNotKept((kind, reason) => reports.push(`${kind}:${reason}`))

const reset = () => { files.clear(); reports.length = 0; available = true; rotated = false }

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
