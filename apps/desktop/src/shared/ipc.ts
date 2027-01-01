import type { AnalyticsEvent, SignInEnd, SignInProvider, TextMenuAction } from './analytics'
import type { SharedFile } from './models'
import type { SSHBridge } from './ssh'
import type { ScreenAgentState } from './computer-access'
import type { AlertKind, DesktopAlert, DeviceLevel } from './alerts'
import type { IslandRect, IslandScreen, IslandSummary } from './island'
import type { SpeechEvent, SpeechLanguages } from './speech'
import type { VoiceKey, VoiceShortcut } from './voice-shortcut'
import type { ErrorReport } from './error-report'
import type { Appearance } from './appearance'

// The bridge between the main process (host lifecycle, loopback HTTP, tray, windows)
// and the renderer (stores and UI). Exposed as `window.codync` by the preload script.

export type HostState =
  | { kind: 'missingBinary' }
  | { kind: 'notInstalled' }
  | { kind: 'starting' }
  | { kind: 'running' }
  | { kind: 'failed'; message: string }

/** This computer's own host, once it answered. */
export interface LocalHost {
  computerId: string
  baseURL: string
  token: string
}

export interface HostSnapshot {
  state: HostState
  local: LocalHost | null
  /** Started against a manually run host (`CODYNC_PORT`). */
  dev: boolean
  logPath: string
}

/** An account computer as the relay last told it: connected (`online`), not (`offline`: a cloud computer asleep, or
 * one that's off), or not yet but on its way (`waking`: the relay is starting a cloud computer asleep). */
export type RelayPresence = 'online' | 'offline' | 'waking'
/** An account computer the relay says isn't connected. */
export type RelayAbsence = Exclude<RelayPresence, 'online'>

export interface CallError {
  status: number
  message: string
  /** An account computer that isn't connected to the relay. */
  presence?: RelayAbsence
  /** The computer turned this app's channel handshake down (`reject unsupportedVersion`, remote-relay.md §6.2). */
  versionRefusal?: VersionRefusal
}

/**
 * What a computer said turning this app's channel handshake down: its version and the oldest app it takes (hosts
 * from 2.58.1), or nothing (a host before 2.58.1, which has no X-Wing: it needs updating).
 */
export interface VersionRefusal {
  version: string | null
  minApp: string | null
}

/** A menu image as PNG data URLs drawn for 1x and 2x screens; each screen shows its own. */
export interface TrayImage {
  x1: string
  x2: string
}

/** The SF Symbols beside the tray menu's actions and its computers. */
export const TRAY_SYMBOLS = [
  'macwindow',
  'qrcode',
  'square.on.square',
  'arrow.down.circle',
  'arrow.clockwise.circle',
  'list.bullet.rectangle',
  'person.crop.circle.badge.checkmark',
  'display',
  'gearshape',
  'power',
  'laptopcomputer',
  'desktopcomputer',
  'macmini',
  'macstudio',
  'macpro.gen3',
  'cloud',
] as const
export type TraySymbol = (typeof TRAY_SYMBOLS)[number]

/** One usage limit in the tray menu: its line and bar, or a note with no bar. */
export interface TrayUsageLine {
  title: string
  bar: TrayImage | null
}

/** One login of an agent with its limits. */
export interface TrayUsageLogin {
  name: string
  lines: TrayUsageLine[]
}

/** An agent's logins, the default one first: one when it has no login profiles. */
export interface TrayUsageAgent {
  name: string
  icon: TrayImage | null
  logins: TrayUsageLogin[]
}

/** A computer's usage limits by agent. */
export interface TrayUsageComputer {
  /** Null while the app has one computer: its agents then list in the menu itself. */
  name: string | null
  symbol: TraySymbol
  agents: TrayUsageAgent[]
}

/** What the tray menu shows; the renderer owns the stores and sends this on every change. */
export interface TraySummary {
  status: string
  canPair: boolean
  bots: { ref: string; name: string; detail: string; working: boolean; avatar: TrayImage | null }[]
  approval: string | null
  /** Every computer with usage limits to show. */
  usage: TrayUsageComputer[]
  screen: {
    enabled: boolean
    subtitle: string
    error: string | null
  } | null
  /** This computer's networks (codync-network), lines already translated; null on hosts without them. */
  networks: { title: string; computers: { label: string; dot: TrayImage | null }[] }[] | null
  /** The Network row's codync-network mark (SF Symbols has none), drawn on every platform; a template image on macOS. */
  networkIcon: TrayImage | null
  /** Windows and Linux: the actions' symbols drawn by the renderer (macOS menus draw SF Symbols); null on macOS. */
  symbols: Partial<Record<TraySymbol, TrayImage>> | null
  needsAttention: boolean
  textSize: number
  usageIconStyle: 'character' | 'original'
  /** The tray and the application menu are system menus, so the main process translates their labels from this. */
  language: 'en' | 'zh' | 'zh-Hant' | 'ja' | 'ko' | 'fr' | 'de' | 'es' | 'pt-BR' | 'ru' | 'it'
}

/** Things the tray menu (or the app menu) asks the window to do. */
export type WindowCommand =
  | { kind: 'openBot'; ref: string }
  /** A system notification was clicked: opens its workflow, or else its bot (`desktop_notification_opened`). */
  | { kind: 'openAlert'; ref: string; alert: AlertKind; workflowId?: string; threadId?: string }
  | { kind: 'stopBot'; ref: string }
  | { kind: 'reviewApprovals' }
  | { kind: 'confirmReset' }
  | { kind: 'upToDate' }
  | { kind: 'setTextSize'; size: number }
  | { kind: 'stepTextSize'; up: boolean | null }
  | { kind: 'setUsageIconStyle'; style: 'character' | 'original' }
  | { kind: 'setRemoteScreen'; on: boolean }
  | { kind: 'computerAccess' }
  | { kind: 'networkSettings' }
  | { kind: 'newBot' }
  | { kind: 'search' }
  /** ⌘F: the find bar over the open conversation. */
  | { kind: 'find' }
  /** ⌘G / ⇧⌘G: the next or previous match of the open find bar. */
  | { kind: 'findStep'; forward: boolean }
  | { kind: 'toggleSidebar' }
  | { kind: 'toggleDetails' }
  | { kind: 'refresh' }
  | { kind: 'respondPermission'; ref: string; entryId: string; optionId: string }
  | { kind: 'sendMessage'; ref: string; text: string }
  /** The voice input shortcut, while the island is off: a double tap starts dictating into the composer, a tap sends. */
  | { kind: 'voiceKey'; key: VoiceKey }
  /** The chat window was shown again after being hidden (`window_opened`). */
  | { kind: 'windowOpened' }

/** What a person is told of an update that went wrong (`UpdateState.error`). */
export type UpdateProblem =
  /** A release that didn't install; `mustMove`: it can't where the app is now. A dialog tells whoever chose it at once. */
  | { kind: 'notInstalled' | 'mustMove'; chosen: boolean }
  /** A check, a download or the host's stop that failed, which only Settings and the menu bar tell. */
  | { kind: 'failed'; message: string }

/** The app's own updates (electron-updater, release builds only). */
export interface UpdateState {
  supported: boolean
  checking: boolean
  availableVersion: string | null
  /** Downloading: percent done (0–100); null when nothing is downloading. */
  downloadPercent: number | null
  /** Downloaded and ready: installs on restart. */
  staged: boolean
  /** Restarting into the staged release (the host stops first). */
  installing: boolean
  autoCheck: boolean
  autoDownload: boolean
  lastCheck: number | null
  /** Stays until the next try, or until a check finds another release or none. */
  error: UpdateProblem | null
}

export interface AccountState {
  /** The persisted session has been restored (or there was none). */
  ready: boolean
  /** This build has a Clerk key and a cloud. */
  configured: boolean
  busy: boolean
  error: string | null
  user: { userId: string; email: string | null; avatarURL: string | null } | null
  cloudURL: string | null
}

/** A dropped, pasted or picked file: its name and bytes. */
export type PickedFile = { name: string; data: Uint8Array }

/** When the main process passed a stream event on, and when the computer last woke from sleep before that (its clock, ms). */
export type StreamStamp = { sentAt: number; awakeSince: number }

/** One event's JSON from a stream, and its stamp when the main process passed it on. */
export type StreamData = (line: string, stamp?: StreamStamp) => void

/** The editing commands of a text field's menu. */
export type TextEdit = Exclude<TextMenuAction, 'suggestion' | 'learn'>

/** What a right-click in a text field found: where, the misspelled word under it ('' for none), and what can be done. */
export interface TextMenuTarget {
  x: number
  y: number
  misspelled: string
  suggestions: string[]
  can: Record<TextEdit, boolean>
}

export interface CodyncBridge {
  platform: 'darwin' | 'linux' | 'win32'
  appName: string
  appScheme: string
  hostPort: number
  appVersion: string
  /** The computer's name ("Kevin's MacBook Pro"). */
  computerName: string
  /** This launch was started by the login item (Open at login). */
  openedAtLogin: boolean
  /** Screenshot/UI checks: CODYNC_DEBUG_OPEN=newBot | newGroup | plugins | computers | <bot name>. */
  debugOpen: string | null
  host: {
    snapshot(): Promise<HostSnapshot>
    onChange(cb: (s: HostSnapshot) => void): () => void
    install(): void
    restart(): void
    /** POST /api/<method> on a loopback host. Rejects with a `CallError`. */
    call(baseURL: string, token: string, method: string, body: unknown, timeoutMs: number): Promise<unknown>
    /** SSE on a loopback host: each `data:` line, then `onEnd` (with an error when it failed). */
    stream(url: string, token: string, onData: StreamData, onEnd: (error: CallError | null) => void): () => void
  }
  /** An account computer over the relay's encrypted channel, with the same calls and streams as `host`. */
  channel: {
    call(computerId: string, signKey: string, method: string, body: unknown, timeoutMs: number): Promise<unknown>
    /** `path`: `/events?…` or `/term/{id}`, as on a loopback host. */
    stream(computerId: string, signKey: string, path: string, onData: StreamData, onEnd: (error: CallError | null) => void): () => void
    /** Each presence the relay tells an open channel, as it comes. */
    onPresence(cb: (p: { computerId: string; presence: RelayPresence }) => void): () => void
  }
  account: {
    state(): Promise<AccountState>
    onChange(cb: (s: AccountState) => void): () => void
    /** Why it ended without an account; null once signed in (or while another sign-in runs). */
    signIn(provider: SignInProvider): Promise<SignInEnd | null>
    signOut(): Promise<void>
    /** Deletes the signed-in Codync account in Clerk; false when it couldn't (nothing changed). */
    deleteAccount(): Promise<boolean>
    /** The signed-in session's JWT for the Codync cloud. */
    token(): Promise<string>
  }
  /** On-device speech recognition (macOS: Apple's, in a helper; unavailable on Linux and Windows). */
  speech: {
    available: boolean
    /** `setting`: the saved language, however it's written. */
    languages(setting: string): Promise<SpeechLanguages>
    /** `locale` null: the computer's language. `pause`: a quiet this many seconds long ends what's being said; null only when it's stopped. */
    start(locale: string | null, pause: number | null): void
    /** Closes the microphone; the last words still come, then `stopped`. A speech model on its way goes on downloading. */
    stop(): void
    /** Stops, a speech model's download too. */
    cancelDownload(): void
    onEvent(cb: (e: SpeechEvent) => void): () => void
    /** The voice input shortcut (Settings → General); always `off` without on-device speech. */
    shortcut(): Promise<VoiceShortcut>
    setShortcut(shortcut: VoiceShortcut): Promise<VoiceShortcut>
    /** A call is on (or over): it has the microphone, so the voice input shortcut does nothing meanwhile. */
    setCalling(on: boolean): void
  }
  ssh: SSHBridge
  /** System notifications for hosts' alerts (shared/alerts.ts): off until the user picks a level, since a phone gets the same ones. */
  notifications: {
    /** False where the system shows none (a Linux desktop without a notification server). */
    supported: boolean
    level(): Promise<DeviceLevel>
    setLevel(level: DeviceLevel): Promise<DeviceLevel>
    /** Windows settings turned this app's notifications off: its last toast was refused, and none has shown since. */
    blocked(): Promise<boolean>
    /** Opens Windows Settings at Notifications. */
    openSettings(): Promise<void>
    /** Shown only when the level sounds for it; a click opens its bot. */
    show(alert: DesktopAlert): void
  }
  /** The notch island (shared/island.ts): its setting, the chat window's summary, and the island window's side. */
  island: {
    /** False where a window can't place itself at the top of the screen (Linux on Wayland). */
    supported: boolean
    enabled(): Promise<boolean>
    setEnabled(on: boolean): Promise<boolean>
    setSummary(summary: IslandSummary): void
    state(): Promise<{ screen: IslandScreen; summary: IslandSummary }>
    onSummary(cb: (summary: IslandSummary) => void): () => void
    onScreen(cb: (screen: IslandScreen) => void): () => void
    /** The pointer reached or left the shape. */
    onHover(cb: (inside: boolean) => void): () => void
    setShape(rect: IslandRect): void
    /** The message field takes the keyboard (the island never does otherwise). */
    setFocusable(on: boolean): void
    /** ⌥Y / ⌥N answer the approval on screen, from any app, while it shows. */
    setKeys(on: boolean): void
    onKey(cb: (answer: 'allow' | 'deny') => void): () => void
    /** The voice input shortcut's taps, from any app, while the island is on. */
    onVoiceKey(cb: (key: VoiceKey) => void): () => void
    respond(ref: string, entryId: string, optionId: string): void
    send(ref: string, text: string): void
    openBot(ref: string): void
    newBot(): void
    openApp(): void
    /** An analytics event from the island window, sent on through the host. */
    track(event: AnalyticsEvent): void
  }
  /** The Codync cloud's `/v1` API with the signed-in session (and the device key for `signed`). */
  cloud: {
    request(method: string, path: string, body: unknown, signed: boolean): Promise<{ ok: true; value: unknown } | { ok: false; error: { status: number; code: string; message: string | null } }>
    /** Asks a Codync Cloud computer for this device's access and waits for its answer (it approves by itself). */
    requestAccess(computerId: string): Promise<{ ok: true; value: { status: string } } | { ok: false; error: { status: number; code: string; message: string | null } }>
  }
  updates: {
    state(): Promise<UpdateState>
    onChange(cb: (s: UpdateState) => void): () => void
    check(): void
    /** Downloads the available release if needed, then restarts into it. */
    install(): void
    setAutoCheck(on: boolean): void
    setAutoDownload(on: boolean): void
  }
  /** Artifacts shown in a frame of their own (`main/artifacts.ts`). */
  artifacts: {
    /** Makes `codync-artifact://<id>` serve this HTML. */
    show(id: string, html: Uint8Array): Promise<void>
    openInBrowser(id: string, html: Uint8Array): Promise<void>
  }
  previews: {
    /** Serves these PDF bytes from an origin of its own until `hide`; the address to frame. */
    show(id: string, pdf: Uint8Array): Promise<string>
    hide(id: string): Promise<void>
  }
  files: {
    begin(file: SharedFile): Promise<string | null>
    write(id: string, offset: number, data: Uint8Array): Promise<void>
    finish(id: string): Promise<void>
    cancel(id: string): Promise<void>
  }
  /** The right-click menu of the chat window's text fields (`main/text-menu.ts`). */
  textMenu: {
    onOpen(cb: (target: TextMenuTarget) => void): () => void
    /** Runs in the field that has the focus. */
    edit(command: TextEdit): void
    /** Adds a word to the spelling dictionary: false when it wasn't taken. */
    learn(word: string): Promise<boolean>
  }
  app: {
    /** Whether someone is looking at this window (shown, and the computer in use), then each change. */
    attended(): Promise<boolean>
    onAttended(cb: (attended: boolean) => void): () => void
    /** Error tracking: an uncaught error in this window (shared/error-report.ts). */
    reportError(report: ErrorReport): void
    /** Opens a web or mail address (or macOS settings) in its app: false when it isn't one, or nothing opened it. */
    openExternal(url: string): Promise<boolean>
    copy(text: string): void
    /** The remote screen keyboard took or lost focus: while it has it, shortcuts go to the other computer, not the menu. */
    remoteKeyboard(on: boolean): void
    /** Files picked in the system dialog: name and bytes. */
    pickFiles(): Promise<PickedFile[]>
    /** A bot export (.zip) picked in the system dialog: its path on this computer, or null. */
    pickExport(): Promise<string | null>
    /** Where to write a bot export (.zip), chosen in the system save dialog: a path on this computer, or null. */
    saveExport(): Promise<string | null>
    readClipboardFiles(): Promise<PickedFile[]>
    setTraySummary(summary: TraySummary): void
    /** Brings the chat window forward (a phone waits for this computer to let it in). */
    showWindow(): void
    onCommand(cb: (command: WindowCommand) => void): () => void
    resetAllData(): Promise<void>
    setLaunchAtLogin(on: boolean): Promise<boolean>
    appearance(): Promise<Appearance>
    setAppearance(value: Appearance): Promise<Appearance>
    showInDock(): Promise<boolean>
    setShowInDock(on: boolean): Promise<boolean>
    /** macOS: whether the menu bar icon is there. */
    showInMenuBar(): Promise<boolean>
    setShowInMenuBar(on: boolean): Promise<boolean>
    launchAtLogin(): Promise<boolean>
    openSettings(url: string): void
    /**
     * Opens `url` in the system browser and resolves with the URL it returns to on `scheme`
     * (`codync://…`), like ASWebAuthenticationSession. Rejects when cancelled or timed out.
     */
    authenticate(url: string, scheme: string): Promise<string>
    /** macOS: registers or removes the Codync Screen agent (SMAppService). */
    screenAgentState(): Promise<ScreenAgentState>
    setScreenAgent(on: boolean): Promise<{ needsApproval: boolean }>
    syncScreenAgent(enabled: boolean): Promise<{ needsApproval: boolean }>
  }
}
