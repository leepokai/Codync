export const SIDE_ASK_ENTER_MS = 220
export const SIDE_ASK_EXIT_MS = 160
export const SIDE_ASK_SHELL_EXIT_ANIMATION = 'side-ask-shell-out'

export type SideAskMotionState = 'closed' | 'open' | 'closing'

export function initialSideAskMotionState(open: boolean): SideAskMotionState {
  return open ? 'open' : 'closed'
}

export function nextSideAskMotionState(
  open: boolean,
  current: SideAskMotionState,
  reducedMotion: boolean,
): SideAskMotionState {
  if (open) return 'open'
  if (current === 'closed') return 'closed'
  if (reducedMotion) return 'closed'
  return 'closing'
}

export function shouldFinishSideAskExit(
  state: SideAskMotionState,
  open: boolean,
  fromShell: boolean,
  animationName: string,
): boolean {
  return !open && state === 'closing' && fromShell && animationName === SIDE_ASK_SHELL_EXIT_ANIMATION
}

export function prefersReducedSideAskMotion(): boolean {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return false
  return window.matchMedia('(prefers-reduced-motion: reduce)').matches
}
