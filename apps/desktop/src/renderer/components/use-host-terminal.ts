import { FitAddon } from '@xterm/addon-fit'
import { WebLinksAddon } from '@xterm/addon-web-links'
import { Terminal } from '@xterm/xterm'
import '@xterm/xterm/css/xterm.css'
import { useEffect, useRef, useState, type RefObject } from 'react'
import { fromBase64, HostError, toBase64, type HostClient } from '../client/host-client'
import type { SetupTerminalFailure } from '@shared/analytics'
import { arrowsOnTab } from '../lib/arrows-on-tab'
import { pastesInTerminal, watchPastes } from '../lib/terminal-paste'
import { followTerminal, startFailure, terminalStream } from '../lib/terminal-follow'
import { useDark } from '../lib/theme'
import { analytics } from '../store/analytics'
import { useStore } from '../store/context'

const openLink = (uri: string) => {
  if (/^https?:/i.test(uri)) void window.codync.app.openExternal(uri)
}

/** The app's own colors: no ground of its own (the page shows through), the ink as text and cursor. */
function appTheme() {
  const css = getComputedStyle(document.documentElement)
  const token = (name: string) => css.getPropertyValue(name).trim()
  const ink = token('--text')
  return { background: 'rgba(0, 0, 0, 0)', foreground: ink, cursor: ink, cursorAccent: token('--background'), selectionBackground: token('--selection') }
}

/** A terminal on the computer, drawn in `surface`: `open` starts it (or finds the one running) and answers its id. */
export interface HostTerminalOptions {
  open: (client: HostClient, cols: number, rows: number) => Promise<string>
  /** Leaving ends it (a setup step); otherwise it keeps running and the next open shows it again. */
  closeOnLeave: boolean
  /** An agent's install or sign-in, not a shell of the user's (default): Ctrl+V pastes in it on Linux too. */
  setup?: boolean
  /** It ended on its own, with `code`. */
  onExit?: () => void
  /** Takes the keys as it opens (default); an install's log, shown folded, doesn't. */
  autoFocus?: boolean
  /** It gave up: it didn't start, or couldn't reattach (a setup step reports it, `setup_terminal_failed`). */
  onFailure?: (reason: SetupTerminalFailure) => void
}

/** The last line with something on it the terminal shows, besides the `$ command` it started with. */
function lastLine(term: Terminal): string {
  const buffer = term.buffer.active
  for (let y = buffer.baseY + buffer.cursorY; y >= 0; y--) {
    // A long line wraps over several rows: read it from its first.
    let start = y
    while (start > 0 && buffer.getLine(start)?.isWrapped) start--
    let text = ''
    for (let row = start; row <= y; row++) text += buffer.getLine(row)?.translateToString(true) ?? ''
    text = text.trim()
    // A spinner's frame or a bare prompt says nothing; the command it started with is shown already.
    if (/\p{L}/u.test(text) && !(start === 0 && text.startsWith('$ '))) return text
    y = start
  }
  return ''
}

/** Everything the terminal printed, as plain text. */
function allText(term: Terminal): string {
  const buffer = term.buffer.active
  const lines: string[] = []
  for (let y = 0; y < buffer.length; y++) lines.push(buffer.getLine(y)?.translateToString(true) ?? '')
  return lines.join('\n').trimEnd()
}

/**
 * Draws a terminal of the computer (`/term/<id>`, typed with `termInput`, sized with `termResize`) in `surface`, for as
 * long as `key` stays the same: what it printed so far, then live; a dropped connection reattaches. Answers how it
 * ended (its exit code) or why it couldn't start.
 */
export function useHostTerminal(surface: RefObject<HTMLDivElement | null>, key: string, { open, closeOnLeave, setup = false, onExit, autoFocus = true, onFailure }: HostTerminalOptions) {
  const store = useStore()
  const dark = useDark()
  const drawn = useRef<Terminal | null>(null)
  const [exitCode, setExitCode] = useState<number | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [termId, setTermId] = useState<string | null>(null)
  /** What it printed last, for a one-line status; empty until it printed anything. */
  const [latest, setLatest] = useState('')

  useEffect(() => {
    const el = surface.current
    if (!el) return
    setExitCode(null)
    setError(null)
    setTermId(null)
    setLatest('')
    const css = getComputedStyle(document.documentElement)
    const scale = parseFloat(css.getPropertyValue('--scale')) || 1
    const term = new Terminal({
      fontFamily: css.getPropertyValue('--mono').trim() || 'monospace',
      fontSize: 12 * scale,
      cursorBlink: true,
      allowTransparency: true,
      theme: appTheme(),
      linkHandler: { activate: (_e, uri) => openLink(uri) },
    })
    const fit = new FitAddon()
    term.loadAddon(fit)
    term.loadAddon(new WebLinksAddon((_e, uri) => openLink(uri)))
    term.open(el)
    drawn.current = term
    fit.fit()
    if (autoFocus) {
      if (!arrowsOnTab()) term.focus()
      // A sheet opened again while it still fades out keeps this terminal, so only the sheet moves the focus in.
      term.textarea?.setAttribute('data-autofocus', '')
    }

    let cancelled = false
    let exited: number | null = null
    let termId: string | null = null
    let size = { cols: term.cols, rows: term.rows }
    let sent = { cols: 0, rows: 0 }
    let follow: ReturnType<typeof followTerminal> | null = null
    // One sender, so keystrokes can't overtake each other.
    let typing = Promise.resolve(true)
    const encoder = new TextEncoder()

    const syncSize = () => {
      const client = store.client
      if (!client || !termId || (size.cols === sent.cols && size.rows === sent.rows)) return
      sent = size
      // eslint-disable-next-line no-restricted-syntax -- the next resize sends the size again
      void client.call('termResize', { term: termId, cols: size.cols, rows: size.rows }).catch(() => {})
    }
    const pastes = watchPastes((outcome) => analytics.track({ event: 'terminal_pasted', terminal: setup ? 'setup' : 'shell', outcome }))
    const send = (bytes: Uint8Array): Promise<boolean> => {
      const client = store.client
      if (exited !== null || !client || !termId) return Promise.resolve(false)
      const id = termId
      typing = typing.then(() => client.call('termInput', { term: id, data: toBase64(bytes) }).then(() => true, () => false))
      return typing
    }
    const type = (bytes: Uint8Array) => pastes.sent(send(bytes))
    // Left to the window, the key pastes; its paste event reaches the terminal like a menu's.
    term.attachCustomKeyEventHandler((event) => {
      const paste = pastesInTerminal(event, window.codync.platform, setup)
      if (paste) pastes.keyed()
      return !paste
    })
    const onPaste = (event: ClipboardEvent) => pastes.arrived(event.clipboardData?.getData('text/plain') ?? '')
    el.addEventListener('paste', onPaste, true)
    const subs = [
      term.onData((d) => type(encoder.encode(d))),
      term.onBinary((d) => type(Uint8Array.from(d, (c) => c.charCodeAt(0) & 0xff))),
      term.onResize(({ cols, rows }) => {
        size = { cols, rows }
        syncSize()
      }),
    ]
    const observer = new ResizeObserver(() => fit.fit())
    observer.observe(el)

    void (async () => {
      let client: HostClient
      let id: string
      try {
        client = await store.ready()
        id = await open(client, size.cols, size.rows)
        if (cancelled) {
          // eslint-disable-next-line no-restricted-syntax -- the host closes a terminal nobody reads
          if (closeOnLeave) void client.call('termClose', { term: id }).catch(() => {})
          return
        }
        termId = id
        setTermId(id)
        sent = size
        syncSize()
      } catch (e) {
        if (cancelled) return
        setError(e instanceof HostError || e instanceof Error ? e.message : String(e))
        onFailure?.(startFailure(e))
        return
      }
      // Reattach after a dropped connection; the host replays the whole scrollback.
      follow = followTerminal({
        stream: terminalStream(() => store.client, id, () => HostError.unreachable()),
        reachable: () => store.connection.kind === 'online',
        onAttach: () => {
          term.reset()
          // A size that didn't reach the computer while it was away goes now (a failed resize already marked it sent).
          sent = { cols: 0, rows: 0 }
          syncSize()
        },
        onOutput: (data) => term.write(fromBase64(data), () => setLatest(lastLine(term))),
        onExit: (code) => {
          exited = code
          setExitCode(code)
        },
      })
      const end = await follow.done
      if (cancelled || end.kind === 'cancelled') return
      if (end.kind === 'exited') onExit?.()
      else {
        setError(end.message)
        onFailure?.(end.kind === 'gone' ? 'gone' : 'reconnect')
      }
    })()

    return () => {
      cancelled = true
      observer.disconnect()
      el.removeEventListener('paste', onPaste, true)
      pastes.stop()
      subs.forEach((s) => s.dispose())
      follow?.stop()
      const client = store.client
      // eslint-disable-next-line no-restricted-syntax -- the host closes a terminal nobody reads
      if (closeOnLeave && exited === null && client && termId) void client.call('termClose', { term: termId }).catch(() => {})
      drawn.current = null
      term.dispose()
    }
    // `open` and `onExit` belong to `key`: a new one comes with a new key.
  }, [store, key])

  // The system's light or dark turns the terminal with the rest of the app.
  useEffect(() => {
    if (drawn.current) drawn.current.options.theme = appTheme()
  }, [dark])

  return {
    exitCode,
    error,
    termId,
    latest,
    focus: () => drawn.current?.focus(),
    text: () => (drawn.current ? allText(drawn.current) : ''),
  }
}
