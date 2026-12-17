// SSH computers (spec §11.4): profiles, tunnel status and the computers they attach.
// The main process runs OpenSSH; the renderer shows the state and attaches a store per tunnel.

/** A computer reached over SSH. Nothing secret: keys stay in ssh-agent or on disk. */
export interface SSHProfile {
  id: string
  /** An `~/.ssh/config` alias or a hostname. */
  host: string
  port: number | null
  user: string | null
  identityFile: string | null
  remotePort: number
  /**
   * POSIX shells only: words prepended to the fixed host probe, for a host inside a container or a namespace
   * (`docker exec -i codync`, `incus exec vm --`). Null or absent probes the SSH computer's own PATH. Install never
   * runs through it: a container carries its host already.
   */
  hostCommandPrefix?: string | null
  /** Remembered after the first connection; a different computer behind the same address is refused. */
  computerId: string | null
  name: string
}

/**
 * The shell an SSH host runs a command in. Windows' OpenSSH server runs `cmd.exe` or PowerShell,
 * neither of which understands the POSIX command lines Codync sends to a Mac or a Linux computer.
 */
export type RemoteShell = 'posix' | 'cmd' | 'powershell'

/** Whether the computer behind a profile answered as a Windows shell (it has no host-only installer). */
export const isWindowsShell = (shell: RemoteShell | undefined) => shell === 'cmd' || shell === 'powershell'

/** A catalog phrase the renderer translates, its `{key}` values, and what ssh printed, shown as written. */
export interface SSHMessage {
  phrase: string
  values?: Record<string, string>
  detail?: string
}

export const sshMessage = (phrase: string, values?: Record<string, string>, detail?: string): SSHMessage => ({ phrase, values, detail })

export type SSHStatus =
  | { kind: 'idle' }
  | { kind: 'connecting'; step: string }
  /** First time: the user compares these fingerprints before anything connects. */
  | { kind: 'confirmHostKey'; name: string; fingerprints: string[] }
  | { kind: 'connected'; localPort: number }
  /** A retry is scheduled. */
  | { kind: 'retrying'; message: SSHMessage }
  /** Needs the user (settings, the remote side, or a security problem); nothing retries. */
  | { kind: 'failed'; message: SSHMessage }
  /**
   * No codync-host there; `failure` is the last Install that didn't finish, with the last lines it printed,
   * and `shell` the remote shell, which decides whether Codync can install the host itself.
   */
  | { kind: 'notInstalled'; failure?: { output: string }; shell?: RemoteShell }
  /** Install runs `install.sh` and `codync-host install` over SSH, then connects. */
  | { kind: 'installing'; step: string }

/** A connected tunnel: the computer behind it, as a loopback host. */
export interface SSHAttachment {
  profileId: string
  computer: { id: string; name: string; signKey: string; boxKey: string | null }
  baseURL: string
  token: string
}

export interface SSHState {
  profiles: SSHProfile[]
  status: Record<string, SSHStatus>
  attachments: SSHAttachment[]
  /** Profiles whose install couldn't keep the host running after logout (`SSH_LINGER_COMMAND`). */
  needsLinger: string[]
}

/** A name ssh takes as a destination without it reading as an option: an alias or a hostname. */
export const isSSHHost = (host: string) => !host.startsWith('-') && /^[A-Za-z0-9._-]+$/.test(host)

/** A `Host` of `~/.ssh/config`, offered as an SSH computer to add. */
export interface SSHConfigHost {
  alias: string
  hostname: string | null
  user: string | null
}

/** Whether the user let Codync read `~/.ssh/config` (asked in Settings → Computers). */
export type SSHConfigAccess = 'ask' | 'allowed' | 'denied'

export interface SSHConfigHosts {
  access: SSHConfigAccess
  /** Empty unless `allowed`. */
  hosts: SSHConfigHost[]
}

/** Needs sudo, so Install can't run it: keeps a Linux host running while no one is logged in. */
export const SSH_LINGER_COMMAND = 'sudo loginctl enable-linger "$USER"'

export const newSSHProfile = (remotePort = 19222): SSHProfile => ({
  id: crypto.randomUUID(),
  host: '',
  port: null,
  user: null,
  identityFile: null,
  remotePort,
  hostCommandPrefix: null,
  computerId: null,
  name: '',
})

export interface SSHBridge {
  state(): Promise<SSHState>
  onChange(cb: (s: SSHState) => void): () => void
  /** Adds or replaces the profile; resolves with a problem to show, or null once saved. */
  save(profile: SSHProfile): Promise<string | null>
  remove(id: string): void
  connect(id: string): void
  disconnect(id: string): void
  trustHostKey(id: string): void
  /** Installs codync-host on a `notInstalled` computer, then connects. */
  install(id: string): void
  /** The system file dialog; the chosen path, or null. */
  chooseKey(): Promise<string | null>
  /** The hosts in `~/.ssh/config`, read only once the user allowed it. */
  configHosts(): Promise<SSHConfigHosts>
  /** The user's answer; `allowed` reads the config right away. */
  setConfigAccess(access: 'allowed' | 'denied'): Promise<SSHConfigHosts>
}
