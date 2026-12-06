import type { AnalyticsEvent, SignInFailure, SignInProvider } from './analytics'
import type { SharedFile } from './models'
import type { SSHBridge } from './ssh'
import type { ScreenAgentState } from './computer-access'
import type { AlertKind, DesktopAlert } from './alerts'
import type { IslandRect, IslandScreen, IslandSummary } from './island'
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
  /** Computers paired from a `codync://pair` link: reached on their own address, no account, no SSH. */
  remote: RemoteComputerInfo[]
  /** This build runs no host: it only reaches computers paired from a link. */
  clientOnly: boolean
}

/** A computer saved from a pairing link, as Settings and the sidebar show it. */
export interface RemoteComputerInfo {
  id: string
  name: string
  signKey: string
  urls: string[]
  cloud: string | null
  boxKey: string | null
  /** The device key's public half when it was paired. */
  device?: string | null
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
  /** A `codync://pair` link opened on this computer: the app shows its Connect field with it filled in. */
  | { kind: 'pairLink'; link: string }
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
  error: string | null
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

export type SpeechEvent =
  /** `ends`: the recognizer marked the end of what was said, without a final result (it starts over after a pause). */
  | { type: 'partial' | 'final'; text: string; ends?: boolean }
  | { type: 'level'; value: number }
  | { type: 'started' }
  | { type: 'stopped' }
  | { type: 'error'; message: string }

/** A dropped, pasted or picked file: its name and bytes. */
export type PickedFile = { name: string; data: Uint8Array }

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
    stream(url: string, token: string, onData: (line: string) => void, onEnd: (error: CallError | null) => void): () => void
  }
  /** An account computer over the relay's encrypted channel, with the same calls and streams as `host`. */
  channel: {
    call(computerId: string, signKey: string, method: string, body: unknown, timeoutMs: number): Promise<unknown>
    /** `path`: `/events?…` or `/term/{id}`, as on a loopback host. */
    stream(computerId: string, signKey: string, path: string, onData: (line: string) => void, onEnd: (error: CallError | null) => void): () => void
    /** Each presence the relay tells an open channel, as it comes. */
    onPresence(cb: (p: { computerId: string; presence: RelayPresence }) => void): () => void
  }
  /** Computers paired from a `codync://pair` link, reached on their own address (no account, no SSH). */
  remote: {
    list(): Promise<RemoteComputerInfo[]>
    /** Proves the link's one-time code to the computer and saves it; rejects with the reason it didn't. */
    add(link: string): Promise<RemoteComputerInfo>
    remove(computerId: string): Promise<boolean>
    call(computerId: string, method: string, body: unknown, timeoutMs: number): Promise<unknown>
    /** `path`: `/events?…` or `/term/{id}`, as on a loopback host. */
    stream(computerId: string, path: string, onData: (line: string) => void, onEnd: (error: CallError | null) => void): () => void
    /** The saved list, when one is paired or removed. */
    onChange(cb: (list: RemoteComputerInfo[]) => void): () => void
  }
  account: {
    state(): Promise<AccountState>
    onChange(cb: (s: AccountState) => void): () => void
    /** Why it ended without an account; null once signed in (or while another sign-in runs). */
    signIn(provider: SignInProvider): Promise<SignInFailure | null>
    signOut(): Promise<void>
    /** Deletes the signed-in Codync account in Clerk; false when it couldn't (nothing changed). */
    deleteAccount(): Promise<boolean>
    /** The signed-in session's JWT for the Codync cloud. */
    token(): Promise<string>
  }
  /** On-device speech recognition (macOS: SFSpeechRecognizer in a helper; unavailable on Linux). */
  speech: {
    available: boolean
    /** The languages it can transcribe, as locale identifiers. */
    locales(): string[]
    /** `locale` null: the computer's language. */
    start(locale: string | null): void
    stop(): void
    onEvent(cb: (e: SpeechEvent) => void): () => void
    /** The voice input shortcut (Settings → General); always `off` without on-device speech. */
    shortcut(): Promise<VoiceShortcut>
    setShortcut(shortcut: VoiceShortcut): Promise<VoiceShortcut>
    /** A call is on (or over): it has the microphone, so the voice input shortcut does nothing meanwhile. */
    setCalling(on: boolean): void
  }
  ssh: SSHBridge
  /** System notifications for hosts' alerts (shared/alerts.ts): off until the user turns them on, since a phone gets the same ones. */
  notifications: {
    /** False where the system shows none (a Linux desktop without a notification server). */
    supported: boolean
    enabled(): Promise<boolean>
    setEnabled(on: boolean): Promise<boolean>
    /** Shown only while turned on; a click opens its bot. */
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
  files: {
    begin(file: SharedFile): Promise<string | null>
    write(id: string, offset: number, data: Uint8Array): Promise<void>
    finish(id: string): Promise<void>
    cancel(id: string): Promise<void>
  }
  app: {
    /** Whether someone is looking at this window (shown, and the computer in use), then each change. */
    attended(): Promise<boolean>
    onAttended(cb: (attended: boolean) => void): () => void
    /** Error tracking: an uncaught error in this window (shared/error-report.ts). */
    reportError(report: ErrorReport): void
    openExternal(url: string): void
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
