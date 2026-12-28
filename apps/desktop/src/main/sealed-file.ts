import { promises as fs } from 'node:fs'
import { dirname } from 'node:path'
import { safeStorage } from 'electron'
import type { SecretKind, SecretNotKept } from '../shared/analytics'

/**
 * Secrets at rest, sealed with the OS's encryption (Keychain, DPAPI, the Linux secret service) and owner-only.
 * Without that encryption nothing is kept: a secret is never written in the clear, and one an older version left in the
 * clear is deleted, so this install signs in again after a restart.
 */

const described: Record<SecretKind, string> = { session: 'the saved account session', device_key: 'the cloud device key' }

let notKept: (kind: SecretKind, reason: SecretNotKept) => void = () => {}
const reported = new Set<string>()

/** Where a secret that couldn't be kept is reported, once per run, kind and reason. */
export function onSecretNotKept(report: (kind: SecretKind, reason: SecretNotKept) => void) {
  notKept = report
}

function report(kind: SecretKind, reason: SecretNotKept) {
  const key = `${kind}:${reason}`
  if (reported.has(key)) return
  reported.add(key)
  notKept(kind, reason)
}

/**
 * Whether Linux sealed this with the key every install shares (Chromium's `v10`, what it falls back to without a secret
 * service): as good as in the clear, though Electron counts it as encryption. Elsewhere `v10` is the Keychain's key.
 */
const sharedKey = (sealed: Buffer) => process.platform === 'linux' && sealed.subarray(0, 3).toString('latin1') === 'v10'

/** Reports a secret that can't be kept and deletes its file (logged when it can't be). */
async function discard(path: string, kind: SecretKind, reason: SecretNotKept) {
  report(kind, reason)
  try {
    await fs.rm(path, { force: true })
  } catch (error) {
    console.error(`could not delete ${described[kind]}`, error)
  }
}

/** The secret, or null when it's missing, unreadable or can't be kept here (an unreadable or unsealed file is deleted). */
export async function readSealed(path: string, kind: SecretKind): Promise<string | null> {
  let sealed: Buffer
  try {
    sealed = await fs.readFile(path)
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== 'ENOENT') console.error(`could not read ${described[kind]}`, error)
    return null
  }
  if (!(await safeStorage.isAsyncEncryptionAvailable()) || sharedKey(sealed)) {
    await discard(path, kind, 'no_encryption')
    return null
  }
  let unsealed: Awaited<ReturnType<typeof safeStorage.decryptStringAsync>>
  try {
    unsealed = await safeStorage.decryptStringAsync(sealed)
  } catch (error) {
    // The key is held back for this run (a Keychain prompt denied, a locked keyring): the copy stays for the next one.
    if (error instanceof Error && error.message.includes('temporarily unavailable')) {
      console.error(`could not unseal ${described[kind]} in this run`, error)
      report(kind, 'no_encryption')
      return null
    }
    // Not sealed with this install's key: one an older version wrote in the clear, or a key that has changed.
    console.error(`could not unseal ${described[kind]}, deleting it`, error)
    await discard(path, kind, 'unreadable')
    return null
  }
  // Sealed with an older key: sealed again with the current one; the secret still counts if that fails.
  if (unsealed.shouldReEncrypt) await writeSealed(path, unsealed.result, kind).catch((error: unknown) => console.error(`could not reseal ${described[kind]}`, error))
  return unsealed.result
}

/** Seals and saves the secret; without the OS's encryption it isn't kept, and any older copy is deleted. */
export async function writeSealed(path: string, text: string, kind: SecretKind) {
  if (!(await safeStorage.isAsyncEncryptionAvailable())) {
    return discard(path, kind, 'no_encryption')
  }
  // Sealing fails while the OS holds its key back (a Keychain prompt denied): the secret then lasts this run only.
  const data = await safeStorage.encryptStringAsync(text).catch((error: unknown) => {
    console.error(`could not seal ${described[kind]}`, error)
    return null
  })
  if (!data || sharedKey(data)) return discard(path, kind, 'no_encryption')
  await fs.mkdir(dirname(path), { recursive: true })
  await fs.writeFile(path, data, { mode: 0o600 })
}
