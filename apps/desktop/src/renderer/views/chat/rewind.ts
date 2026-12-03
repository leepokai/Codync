import type { MenuItem } from '../../components/Menu'

/** The Rewind action, the same in a hover bar and a menu. */
export const REWIND_ACTION = { title: 'Rewind to here', icon: 'clock.arrow.circlepath' } as const

export const rewindItem = (rewind: () => void): MenuItem => ({ ...REWIND_ACTION, action: rewind })
