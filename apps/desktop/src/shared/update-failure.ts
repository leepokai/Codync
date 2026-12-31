// What the desktop app's own update ran into (`app_update_failed`'s `error`): a category, never the error's
// message, which can hold paths and addresses (docs/features/analytics.md).

/** `unpack`: macOS's installer refused the download; `swap`: the app closed for the release and opened again without it. */
export type AppUpdateStage = 'check' | 'download' | 'unpack' | 'prepare' | 'install' | 'swap'
export type AppUpdateError = 'network' | 'read_only' | 'permission' | 'disk_full' | 'signature' | 'feed' | 'app_running' | 'not_run' | 'other'

/** What a person is told of a release that didn't install, in the app's words, never the system's (`UpdateState.error`). */
export const MOVE_TO_APPLICATIONS = "Codync can't update itself where it is now. Move it to the Applications folder, open it there and update again."
export const NOT_INSTALLED = "The update didn't install. Try again, or download Codync again from codync.dev. Your bots and chats stay."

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

/** What macOS's installer names its errors by. Its words are in the Mac's language. */
const INSTALLER_ERRORS: Record<string, AppUpdateError> = {
  'NSPOSIXErrorDomain 1': 'permission',
  'NSPOSIXErrorDomain 13': 'permission',
  'NSCocoaErrorDomain 513': 'permission',
  'NSPOSIXErrorDomain 28': 'disk_full',
  'NSCocoaErrorDomain 640': 'disk_full',
  'NSPOSIXErrorDomain 30': 'read_only',
  'NSCocoaErrorDomain 642': 'read_only',
  'SQRLInstallerErrorDomain -9': 'app_running',
}

/** Why macOS's installer (ShipIt) gave up, by the last failure in its log since `at`; `not_run` when it wrote nothing since. */
export function installerFailure(log: string, at: number): AppUpdateError {
  // 2026-12-31 21:31:17.923 ShipIt[6816:15668] Installation error: Error Domain=NSPOSIXErrorDomain Code=13 "…", in local time.
  const lines = log.split('\n').filter((line) => /ShipIt\[[\d:]+\] /.test(line) && Date.parse(line.slice(0, 23).replace(' ', 'T')) >= at)
  if (lines.length === 0) return 'not_run'
  const failure = lines.findLast((line) => /\] Installation (error|cancelled): /.test(line)) ?? ''
  // An error can hold the one behind it.
  for (const [, domain, code] of failure.matchAll(/Domain=(\w+) Code=(-?\d+)/g)) {
    const known = domain === 'SQRLCodeSignatureErrorDomain' ? 'signature' : INSTALLER_ERRORS[`${domain} ${code}`]
    if (known) return known
  }
  return 'other'
}
