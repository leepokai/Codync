import type { TerminalKind, TerminalPasteOutcome } from '@shared/analytics'

type Key = Pick<KeyboardEvent, 'type' | 'key' | 'ctrlKey' | 'metaKey' | 'altKey' | 'shiftKey'>

/**
 * Whether a key pastes into a terminal instead of going to the program in it. xterm.js sends Ctrl+V on as a control
 * character and stops the event, so a sign-in code never got in (#1634). On Windows it pastes in every terminal, as in
 * Windows' own; on Linux only in a `setup` one, which asks for a code: a shell there keeps it (vim's block selection)
 * and pastes with Ctrl+Shift+V, as terminals there do. macOS pastes with ⌘V, which the terminal leaves alone.
 */
export function pastesInTerminal({ type, key, ctrlKey, metaKey, altKey, shiftKey }: Key, platform: string, kind: TerminalKind): boolean {
  if (type !== 'keydown' || key.toLowerCase() !== 'v' || !ctrlKey || metaKey || altKey || platform === 'darwin') return false
  return shiftKey || kind === 'setup' || platform === 'win32'
}

/** How long after its key a paste may take to arrive. */
const PASTE_WAIT_MS = 1000

/**
 * Tells how each paste into a terminal ended (`done`): `keyed` when its shortcut was pressed, `arrived` with the text,
 * then `sent` with what became of it. A key no paste followed is `ignored`.
 */
export function watchPastes(done: (outcome: TerminalPasteOutcome) => void) {
  let waiting: ReturnType<typeof setTimeout> | undefined
  let sending = false
  return {
    keyed() {
      clearTimeout(waiting)
      waiting = setTimeout(() => done('ignored'), PASTE_WAIT_MS)
    },
    arrived(text: string) {
      clearTimeout(waiting)
      sending = text !== ''
      if (!sending) done('empty')
    },
    /** What the terminal typed next, a paste's text or a key: `reached` says whether the computer took it. */
    sent(reached: Promise<boolean>) {
      if (!sending) return
      sending = false
      void reached.then((ok) => done(ok ? 'done' : 'failed'))
    },
    stop: () => clearTimeout(waiting),
  }
}
