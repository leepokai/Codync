// Loaded into the running window by e2e/update-not-installed.spec.ts (through the dev server): what the app says when the
// update someone chose didn't install, which a sandbox (a development build, no updates) never does.
import type { UpdateState } from '../src/shared/ipc'
import { MOVE_TO_APPLICATIONS, NOT_INSTALLED } from '../src/shared/update-failure'
import { UpdateNotInstalled } from '../src/renderer/views/UpdateNotInstalled'
import { mountOverlay } from './overlay'

const updates: UpdateState = {
  supported: true, checking: false, availableVersion: '9.9.9', downloadPercent: null, staged: false, installing: false, notInstalled: true,
  autoCheck: true, autoDownload: true, lastCheck: null, error: NOT_INSTALLED,
}

/** `where`: whether it can install where the app is (`in place`), or only once the app is moved (`moved`). */
export const mount = (where: 'in place' | 'moved') => mountOverlay(
  'e2e-update-not-installed',
  <UpdateNotInstalled updates={where === 'moved' ? { ...updates, error: MOVE_TO_APPLICATIONS } : updates} />,
  // The dialog draws itself over the window, so its own place needs no room.
  'display:none',
)
