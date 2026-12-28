import { promises as fs } from 'node:fs'
import { dirname } from 'node:path'
import { safeStorage } from 'electron'

/** Secrets at rest: sealed with the OS keychain when it's available, owner-only either way. */

/** The file's text, or null when it's missing or unreadable (logged as `what`). */
export async function readSealed(path: string, what: string): Promise<string | null> {
  try {
    const sealed = await fs.readFile(path)
    return safeStorage.isEncryptionAvailable() ? safeStorage.decryptString(sealed) : sealed.toString('utf8')
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== 'ENOENT') console.error(`could not read ${what}`, error)
    return null
  }
}

export async function writeSealed(path: string, text: string) {
  const data = safeStorage.isEncryptionAvailable() ? safeStorage.encryptString(text) : Buffer.from(text)
  await fs.mkdir(dirname(path), { recursive: true })
  await fs.writeFile(path, data, { mode: 0o600 })
}
