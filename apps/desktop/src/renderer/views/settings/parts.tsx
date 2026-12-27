import type { ReactNode } from 'react'
import { useTr } from '../../lib/use-language'
import { Spacer } from '../../components/Stack'
import { Text } from '../../components/Text'
import type { BotStore } from '../../store/bot-store'
import { relativeTime } from '../chat/chat-items'
import './settings.css'

export const isMac = window.codync.platform === 'darwin'
/** "this Mac" on macOS; "this computer" elsewhere. */
export const thisMac = isMac ? 'this Mac' : 'this computer'

/** The icon for a device by its account platform: phones, Macs, and other desktops. */
export function deviceIcon(platform: string | null | undefined) {
  return platform === 'ios' ? 'iphone' : platform === 'macos' ? 'laptopcomputer' : 'desktopcomputer'
}

/** A section's title row (the CardSection heading). */
export function SectionHeader({ title, children }: { title: string; children?: ReactNode }) {
  const tr = useTr()
  return (
    <div className="settings-section-header">
      <Text as="h3" size="body" weight="semibold" tone="text">{tr(title)}</Text>
      <Spacer />
      {children}
    </div>
  )
}

export { errorText } from '../../lib/error-text'

/** One short line for a computer's connection, used next to its name. */
export function statusText(store: BotStore) {
  if (store.isUpdating) return 'Updating…'
  const c = store.connection
  switch (c.kind) {
    case 'online':
      return store.mismatch ? 'Needs update' : 'Online'
    case 'connecting':
      return 'Connecting…'
    case 'computerOffline':
      if (store.isWaking) return 'Waking the computer…'
      return c.lastSeen ? `Offline · seen ${relativeTime.day(c.lastSeen)}` : 'Offline'
    case 'offline':
      return "Can't reach"
    case 'unauthorized':
      return c.message
    case 'unpaired':
      return 'Not paired'
  }
}

/** The live client, or null while the computer isn't connected (kit's `store.client`). */
export const liveClient = (store: BotStore) => (store.connection.kind === 'online' ? store.client : null)
