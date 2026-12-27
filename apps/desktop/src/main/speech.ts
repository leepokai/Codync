import { execFile, spawn, type ChildProcess } from 'node:child_process'
import { existsSync } from 'node:fs'
import { join } from 'node:path'
import { promisify } from 'node:util'
import { app, ipcMain, type WebContents } from 'electron'
import type { SpeechEvent, SpeechLanguages } from '../shared/speech'
import { dataDir } from './host-controller'

// On-device speech for dictation and calls: a small Swift helper (native/speech-macos) hears the microphone with Apple's
// recognizers and prints what's said as JSON lines. macOS only.

function helperPath() {
  const candidates = app.isPackaged
    ? [join(process.resourcesPath, 'codync-speech')]
    : [
        // An end-to-end test's stand-in (e2e/on-device-speech.spec.ts).
        join(dataDir, 'codync-speech'),
        join(__dirname, '../../native/speech-macos/.build/release/codync-speech'),
        join(__dirname, '../../native/speech-macos/.build/debug/codync-speech'),
      ]
  return candidates.find((path) => existsSync(path)) ?? null
}

/** Whether this build can transcribe on device. */
export const speechAvailable = () => process.platform === 'darwin' && helperPath() !== null

let child: ChildProcess | null = null
let listener: WebContents | null = null
/** Bumped per start: a stopping process may still deliver its last words, an older one may not. */
let generation = 0

function emit(event: SpeechEvent) {
  if (listener && !listener.isDestroyed()) listener.send('speech:event', event)
}

const watched = new WeakSet<WebContents>()

/** A page that crashed, reloaded or closed never says it's done: the microphone closes with it. */
function closeWithPage(page: WebContents) {
  if (watched.has(page)) return
  watched.add(page)
  const close = () => {
    if (page === listener) stop('SIGTERM')
  }
  page.on('did-navigate', close)
  page.on('render-process-gone', close)
  page.on('destroyed', close)
}

function start(sender: WebContents, locale: string | null, pause: number | null) {
  stop('SIGTERM')
  closeWithPage(sender)
  // Another window's dictation or call loses the helper, and its exit (an older generation) won't say so.
  if (listener && listener !== sender) emit({ type: 'stopped' })
  listener = sender
  const path = helperPath()
  if (!path) return emit({ type: 'error', kind: 'unavailable' })
  const args = [...(locale ? ['--locale', locale] : []), ...(pause ? ['--pause', String(pause)] : [])]
  // Its stderr is the system's own log: nobody reads it, and a full pipe would stop the helper.
  const proc = spawn(path, args, { stdio: ['pipe', 'pipe', 'ignore'] })
  const mine = ++generation
  child = proc
  let buffer = ''
  // Decoded as a stream: a long line comes in pieces, cut anywhere in a character.
  proc.stdout.setEncoding('utf8')
  proc.stdout.on('data', (chunk: string) => {
    buffer += chunk
    let nl: number
    while ((nl = buffer.indexOf('\n')) >= 0) {
      const line = buffer.slice(0, nl)
      buffer = buffer.slice(nl + 1)
      try {
        if (generation === mine) emit(JSON.parse(line) as SpeechEvent)
      } catch (error) {
        console.error('speech: unreadable line from the helper', line, error)
      }
    }
  })
  // Not `exit`, which can come before the last words are read.
  proc.on('close', (code) => {
    if (child === proc) child = null
    if (generation !== mine) return
    // The helper says why it ends and exits with 0: anything else, unless it was stopped while it still started, is a crash.
    if (code !== 0 && !proc.killed) emit({ type: 'error', kind: 'recognition' })
    emit({ type: 'stopped' })
  })
  proc.on('error', (error) => {
    console.error("speech: the helper can't run", error)
    if (generation === mine) emit({ type: 'error', kind: 'unavailable' })
  })
}

/** `SIGTERM`: the microphone closes and the last words still come. `SIGINT`: a speech model's download stops too. */
function stop(signal: 'SIGTERM' | 'SIGINT') {
  const proc = child
  child = null
  if (proc && !proc.killed) proc.kill(signal)
}

/** The languages the helper hears, and the one of them `setting` is. */
async function languages(setting: string): Promise<SpeechLanguages> {
  const path = helperPath()
  if (!path) return { ids: [], picked: null }
  try {
    const { stdout } = await promisify(execFile)(path, ['--languages', setting], { timeout: 5000 })
    return { picked: null, ...(JSON.parse(stdout) as Partial<SpeechLanguages> & Pick<SpeechLanguages, 'ids'>) }
  } catch (error) {
    console.error("speech: the helper can't list its languages", error)
    return { ids: [], picked: null }
  }
}

export function registerSpeech() {
  ipcMain.on('speech:available', (e) => (e.returnValue = speechAvailable()))
  ipcMain.handle('speech:languages', (_, setting: string) => languages(setting))
  ipcMain.on('speech:start', (e, locale: string | null, pause: number | null) => start(e.sender, locale, pause))
  // Only the window using the helper stops it: one that lost it to another window has nothing to stop.
  ipcMain.on('speech:stop', (e) => {
    if (e.sender === listener) stop('SIGTERM')
  })
  ipcMain.on('speech:cancelDownload', (e) => {
    if (e.sender === listener) stop('SIGINT')
  })
  app.on('before-quit', () => stop('SIGTERM'))
}
