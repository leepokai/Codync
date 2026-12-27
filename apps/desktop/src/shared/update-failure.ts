// What the desktop app's own update ran into (`app_update_failed`'s `error`): a category, never the error's
// message, which can hold paths and addresses (docs/features/analytics.md).

export type AppUpdateStage = 'check' | 'download' | 'install' | 'prepare'
export type AppUpdateError = 'network' | 'read_only' | 'permission' | 'disk_full' | 'signature' | 'feed' | 'other'

const NETWORK = /^(ENOTFOUND|ECONNRESET|ECONNREFUSED|ETIMEDOUT|EAI_AGAIN|ENETUNREACH|EHOSTUNREACH|ECONNABORTED)$/

/** The category of an electron-updater or Squirrel.Mac failure. */
export function updateFailure(error: unknown): AppUpdateError {
  const code = typeof error === 'object' && error !== null && 'code' in error ? String(error.code) : ''
  const message = error instanceof Error ? error.message : String(error)
  if (NETWORK.test(code) || /net::ERR_|socket hang up|getaddrinfo|network/i.test(message)) return 'network'
  // Squirrel.Mac refuses an app run from a disk image or a translocated (quarantined) copy.
  if (/read-only volume|translocat/i.test(message) || code === 'EROFS') return 'read_only'
  if (code === 'EACCES' || code === 'EPERM' || /permission denied|not permitted/i.test(message)) return 'permission'
  if (code === 'ENOSPC' || /no space left/i.test(message)) return 'disk_full'
  if (code === 'ERR_UPDATER_INVALID_SIGNATURE' || /code signature|not signed|signature/i.test(message)) return 'signature'
  if (code.startsWith('ERR_UPDATER_')) return 'feed'
  return 'other'
}
