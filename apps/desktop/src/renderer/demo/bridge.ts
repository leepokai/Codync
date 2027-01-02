import type { AccountState, CallError, CodyncBridge, HostSnapshot, TextMenuTarget, UpdateState, WindowCommand } from '@shared/ipc'
import type { IslandSummary } from '@shared/island'
import type { SpeechEvent } from '@shared/speech'
import type { SSHState } from '@shared/ssh'
import { FakeHost } from './fake-host'
import { demoOnly } from './notice'
import { draftFilesDatabase, draftTextsDatabase } from '../store/draft-files'
import { macBook, macMini } from './story'
import { version as released } from '../../../package.json'

// `window.codync` for the browser: this Mac's running host and a Mac mini connected over SSH, each
// served by a `FakeHost` at its own base URL; everything else signed out or a no-op, and
// what only the installed app does shows the demo notice (notice.ts).
// Imported before the renderer so module-level reads see it.

const LOCAL_URL = 'http://demo.invalid'
/** A MacBook Pro's. */
const NOTCH = { width: 185, height: 32 }
const MINI_URL = 'http://mini.demo.invalid'
/** Built for the UI screenshots (vite.demo.config.ts), not for the website. */
const screenshots = import.meta.env.MODE === 'screenshots'
// Written out, so the website's build leaves the file out.
const more = import.meta.env.MODE === 'screenshots' ? await import('./screens') : null
const version = more?.VERSION ?? released
/** Where a screenshot starts when not in the chats (`?start=`): the first run's pages, a computer without a host, or with
 * its other computer gone offline. */
const start = screenshots ? new URLSearchParams(location.search).get('start') : null
const [local, mini] = more?.computers ?? [macBook, macMini]
const hosts = new Map([[LOCAL_URL, new FakeHost(version, local, more)], [MINI_URL, new FakeHost(version, mini, more)]])
const hostAt = (url: string) => hosts.get(new URL(url).origin)!
/** The story in long words (`?words=long`), for the check that text stays in its box (e2e/screenshots). */
const long = import.meta.env.MODE === 'screenshots' && new URLSearchParams(location.search).get('words') === 'long' ? await import('./long-words') : null
const none = () => () => {}
/** What the notch island shows in its pictures, once island.ts has it: that needs this bridge first. */
export interface IslandStory { summary(): IslandSummary; onSummary(listener: (summary: IslandSummary) => void): () => void }
export let showIsland: (story: IslandStory) => void
const island = new Promise<IslandStory>((shown) => { showIsland = shown })
/** What only the installed app does: the demo notice, and the call does nothing. */
const notice = async <T>(value: T) => demoOnly(value)
/** For calls no demo screen makes without an account or another computer (relay, cloud): never reached in the story. */
const UNREACHABLE = 'The web demo has no Codync account or relay.'

const snapshot: HostSnapshot = {
  state: { kind: start === 'no-host' ? 'notInstalled' : 'running' },
  local: start === 'no-host' ? null : { computerId: macBook.id, baseURL: LOCAL_URL, token: 'demo' },
  dev: false,
  logPath: '',
}
const account: AccountState = { ready: true, configured: start === 'welcome', busy: false, error: null, user: null, cloudURL: null }
const sshState: SSHState = start === 'no-host' ? { profiles: [], status: {}, attachments: [], needsLinger: [] } : {
  profiles: [{ id: 'mini', host: 'mac-mini', port: null, user: null, identityFile: null, remotePort: 19222, computerId: macMini.id, name: macMini.name }],
  status: { mini: { kind: 'connected', localPort: 19223 } },
  attachments: [{ profileId: 'mini', computer: { id: macMini.id, name: macMini.name, signKey: '', boxKey: null }, baseURL: MINI_URL, token: 'demo' }],
  needsLinger: [],
}
const updates: UpdateState = {
  supported: false, checking: false, availableVersion: null, downloadPercent: null, staged: false, installing: false,
  autoCheck: false, autoDownload: false, lastCheck: null, error: null,
}

/** On-device speech that never hears anything: dictating shows the notice and stops at once; a call shows the
 *  notice and stays quiet until it's hung up (a stop before it started would read as a failed call). */
const speechListeners = new Set<(e: SpeechEvent) => void>()
let calling = false
const speech: Omit<CodyncBridge['speech'], 'shortcut' | 'setShortcut'> = {
  available: true,
  languages: async () => ({ ids: [], picked: null }),
  start() {
    // A screenshot shows a call that listens.
    if (screenshots) return void setTimeout(() => speechListeners.forEach((l) => l({ type: 'started', engine: 'speech_transcriber' })), 0)
    demoOnly()
    if (!calling) setTimeout(() => speechListeners.forEach((l) => l({ type: 'stopped' })), 0)
  },
  stop() {},
  cancelDownload() {},
  onEvent(listener) {
    speechListeners.add(listener)
    return () => speechListeners.delete(listener)
  },
  setCalling(on) {
    calling = on
  },
}

/** What the main process tells the window, which a screenshot sends as the event `name` (e2e/screenshots/demo.ts). */
const told = <T>(name: string) => (cb: (detail: T) => void) => {
  const hear = (e: Event) => cb((e as CustomEvent<T>).detail)
  addEventListener(name, hear)
  return () => removeEventListener(name, hear)
}

const bridge: CodyncBridge = {
  platform: 'darwin',
  appName: 'Codync',
  appScheme: 'codync',
  hostPort: 19222,
  appVersion: version,
  computerName: macBook.name,
  openedAtLogin: false,
  // Opens the group at launch, like the website's screenshot.
  debugOpen: long ? long.inLongWords('Ship room', 'name') : 'Ship room',
  host: {
    snapshot: async () => snapshot,
    onChange: none,
    install() {},
    restart() {},
    async call(baseURL, _token, method, body) {
      // As long as a real host takes; a screenshot has no answer to wait for once the page is still.
      await new Promise((r) => setTimeout(r, screenshots ? 0 : 30))
      try {
        const asked = (body ?? {}) as Record<string, unknown>
        if (long) return long.inLongWords(await hostAt(baseURL).call(method, long.inShortWords(asked)))
        return await hostAt(baseURL).call(method, asked)
      } catch (e) {
        throw (e as CallError).status ? e : ({ status: 500, message: String(e) } satisfies CallError)
      }
    },
    stream(url, _token, onData, onEnd) {
      const since = Number(new URL(url).searchParams.get('since') ?? 0)
      const listen = () => hostAt(url).subscribe(since, long ? (line) => onData(JSON.stringify(long.inLongWords(JSON.parse(line)))) : onData)
      if (start !== 'offline' || !url.startsWith(MINI_URL)) return listen()
      // Reached once, and never again.
      const stop = since ? () => {} : listen()
      setTimeout(() => { stop(); onEnd({ status: 503, message: UNREACHABLE }) }, 0)
      return stop
    },
  },
  channel: {
    call: async () => { throw { status: 503, message: UNREACHABLE } },
    stream: (_c, _k, _p, _d, onEnd) => {
      onEnd({ status: 503, message: UNREACHABLE })
      return () => {}
    },
    onPresence: none,
  },
  account: {
    state: async () => account,
    onChange: none,
    signIn: () => notice(null),
    signOut: async () => {},
    deleteAccount: async () => false,
    token: () => Promise.reject(new Error(UNREACHABLE)),
  },
  speech: { ...speech, shortcut: async () => 'off', setShortcut: async () => 'off' },
  ssh: {
    state: async () => sshState,
    onChange: none,
    save: () => notice(null),
    remove() {},
    connect() {},
    disconnect() {},
    trustHostKey() {},
    install() {},
    chooseKey: async () => null,
    configHosts: async () => ({ access: 'denied', hosts: [] }),
    setConfigAccess: async () => ({ access: 'denied', hosts: [] }),
  },
  notifications: {
    supported: false,
    level: async () => 'off',
    setLevel: async () => 'off',
    blocked: async () => false,
    openSettings: async () => {},
    show() {},
  },
  island: {
    supported: false,
    enabled: async () => false,
    setEnabled: async () => false,
    setSummary() {},
    state: async () => ({ screen: { notch: NOTCH }, summary: (await island).summary() }),
    onSummary(listener) {
      const listening = island.then((story) => story.onSummary(listener))
      return () => void listening.then((stop) => stop())
    },
    onScreen: none,
    // The pointer rests on it, so it stays open.
    onHover(listener) {
      void island.then(() => listener(true))
      return () => {}
    },
    setShape() {},
    setFocusable() {},
    setKeys() {},
    onKey: none,
    onVoiceKey: none,
    respond() {},
    send() {},
    openBot() {},
    newBot() {},
    openApp() {},
    track() {},
  },
  cloud: {
    request: async () => ({ ok: false, error: { status: 503, code: 'demo', message: UNREACHABLE } }),
    requestAccess: async () => ({ ok: false, error: { status: 503, code: 'demo', message: UNREACHABLE } }),
  },
  updates: { state: async () => updates, onChange: none, check() {}, install() {}, setAutoCheck() {}, setAutoDownload() {} },
  artifacts: { show: async () => {}, openInBrowser: () => notice(undefined) },
  previews: { show: () => notice(''), hide: async () => {} },
  files: { begin: () => notice(null), write: async () => {}, finish: async () => {}, cancel: async () => {} },
  textMenu: { onOpen: screenshots ? told<TextMenuTarget>('text-menu') : none, edit() {}, learn: async () => false },
  app: {
    attended: async () => true,
    onAttended: none,
    reportError() {},
    openExternal: (url) => {
      // With `noopener` the page gives no handle back, so there is nothing to tell a blocked one by.
      window.open(url, '_blank', 'noopener')
      return Promise.resolve(true)
    },
    // eslint-disable-next-line no-restricted-syntax -- the demo has nothing to report a refused copy to
    copy: (text) => void navigator.clipboard?.writeText(text).catch(() => {}),
    remoteKeyboard: none,
    pickFiles: async () => [],
    pickExport: async () => null,
    saveExport: async () => null,
    readClipboardFiles: async () => [],
    setTraySummary() {},
    showWindow() {},
    onCommand: screenshots ? told<WindowCommand>('menu-command') : none,
    resetAllData: async () => {},
    setLaunchAtLogin: async () => false,
    appearance: async () => 'system',
    setAppearance: async (value) => value,
    showInDock: async () => true,
    setShowInDock: async () => true,
    showInMenuBar: async () => true,
    setShowInMenuBar: async () => true,
    launchAtLogin: async () => false,
    openSettings() {},
    // A sign-in the user leaves: the caller stops quietly.
    authenticate: () => notice(null).then(() => Promise.reject(new Error(UNREACHABLE))),
    screenAgentState: async () => ({ available: true, needsApproval: false, registered: true }),
    setScreenAgent: () => notice({ needsApproval: false }),
    syncScreenAgent: async () => ({ needsApproval: false }),
  },
}

// Every visit starts from the story: no mirror cache, drafts (their files included) or computer filter, order or folding from a
// previous visit, onboarding done, no GitHub star ask, Ko-fi invitation or What's new over the demo.
try {
  if (screenshots) localStorage.clear()
  for (const key of Object.keys(localStorage)) if (key.startsWith('codync-')) localStorage.removeItem(key)
  for (const key of ['hiddenComputers', 'computerOrder', 'collapsedComputerSections']) localStorage.removeItem(key)
  indexedDB.deleteDatabase(draftFilesDatabase)
  indexedDB.deleteDatabase(draftTextsDatabase)
  if (start !== 'welcome') localStorage.setItem('macAccountOnboardingCompleted', 'true')
  if (start !== 'access') localStorage.setItem('computerAccessSetup', JSON.stringify('later'))
  localStorage.setItem('githubStarAsk', JSON.stringify({ kind: 'done' }))
  localStorage.setItem('kofiAsk', JSON.stringify({ asked: 3, day: 0 }))
  localStorage.setItem('whatsNewSeen', JSON.stringify(version))
// eslint-disable-next-line no-restricted-syntax -- the demo runs without storage too
} catch {}

// The dark palette everywhere (vite.demo.config.ts does the same for the CSS), but not in the UI screenshots.
if (!screenshots) {
  const matchMedia = window.matchMedia.bind(window)
  window.matchMedia = (query) => matchMedia(query.includes('prefers-color-scheme: dark') ? 'all' : query)
}

window.codync = bridge
