import { win32 } from 'node:path'
import type { RemoteShell, SSHProfile } from '../shared/ssh.ts'
import type { Resolved } from './ssh-parse.ts'

// Preserve the login shell's PATH, then try the supported installers and the Mac app bundle.
const REMOTE_PATH = '$PATH:/opt/homebrew/bin:/usr/local/bin:/home/linuxbrew/.linuxbrew/bin:$HOME/.local/bin:/Applications/Codync.app/Contents/Resources'

/** Where the Windows installer puts the desktop app, with the bundled `codync-host.exe` in its resources. */
const WINDOWS_RESOURCES = 'Programs\\codync-desktop\\resources'
const WINDOWS_DEV_RESOURCES = 'Programs\\codync-desktop-dev\\resources'

/**
 * One probe every default shell answers: `cmd.exe` expands `%OS%`, PowerShell `$env:OS`, a POSIX shell
 * neither. So the reply names the shell before anything is sent that only one of them understands.
 */
export const REMOTE_PROBE = 'echo %OS% $env:OS'

/** The shell that answered the probe; a reply without Windows' `OS` is a POSIX shell's. */
export const remoteShell = (stdout: string): RemoteShell =>
  !stdout.includes('Windows_NT') ? 'posix' : stdout.includes('$env:OS') ? 'cmd' : 'powershell'

/** A Mac or Linux computer: the login shell's PATH, or the development host's two fixed locations. */
const posixInfoCommand = (port: number, dev: boolean) => dev
  ? `sh -lc 'export CODYNC_HOME="$HOME/.codync-dev"; if [ -x "/Applications/Codync Dev.app/Contents/Resources/codync-host" ]; then exec "/Applications/Codync Dev.app/Contents/Resources/codync-host" info --json --port ${port}; elif [ -x "$HOME/.local/bin/codync-dev-host" ]; then exec "$HOME/.local/bin/codync-dev-host" info --json --port ${port}; else exit 127; fi'`
  : `sh -lc 'PATH="${REMOTE_PATH}" codync-host info --json --port ${port}'`

/**
 * A host inside a container or a namespace: `prefix` (`docker exec -i codync`, `incus exec vm --`) runs before the
 * fixed probe inside the POSIX shell, so identity and the loopback token come from inside it. Validated free of
 * single quotes and control characters before it enters this single-quoted command (`validate`). The lookup
 * folders above don't apply: the container carries its host in its own PATH.
 */
const prefixedHostCommand = (port: number, prefix: string, dev: boolean, invocation: string) => {
  // `sh` inside the container adds the supported user-install folder to its non-login PATH. `\$HOME`
  // and `\$PATH` survive the SSH computer's shell, so they expand inside the container, not outside it.
  const path = 'export PATH=\\"\\$HOME/.local/bin:\\$PATH\\"'
  if (!dev) return `sh -lc '${prefix} sh -c "${path}; exec codync-host ${invocation} --port ${port}"'`
  // A dev build there may carry either binary name. Prefer the Linux dev install's name; either way
  // the data identity is the fixed dev folder.
  const data = 'export CODYNC_HOME=\\"\\$HOME/.codync-dev\\"'
  return `sh -lc '${prefix} sh -c "${path}; ${data}; if command -v codync-dev-host >/dev/null 2>&1; then exec codync-dev-host ${invocation} --port ${port}; else exec codync-host ${invocation} --port ${port}; fi"'`
}

const prefixedInfoCommand = (port: number, prefix: string, dev: boolean) => prefixedHostCommand(port, prefix, dev, 'info --json')

/** The stdio side of one container connection. The binary connects to loopback inside its own namespace. */
export const remoteBridgeCommand = (port: number, folder: string, prefix: string) =>
  prefixedHostCommand(port, prefix, folder === '.codync-dev', 'bridge')

/** cmd.exe: the app's own folder after the user's PATH, and a missing host exits 127, as a POSIX shell's would. */
const cmdInfoCommand = (port: number, dev: boolean) => {
  if (!dev) return `set "PATH=%PATH%;%LOCALAPPDATA%\\${WINDOWS_RESOURCES}" && (where codync-host >nul 2>nul || exit 127) && codync-host info --json --port ${port}`
  const exe = `%LOCALAPPDATA%\\${WINDOWS_DEV_RESOURCES}\\codync-host.exe`
  return `set "CODYNC_HOME=%USERPROFILE%\\.codync-dev" && (if not exist "${exe}" exit 127) && "${exe}" info --json --port ${port}`
}

/** PowerShell: single quotes only, so the double quotes sshd puts around the command can't end a string of ours. */
const powershellInfoCommand = (port: number, dev: boolean) => {
  const report = `info --json --port ${port}; exit $LASTEXITCODE`
  if (!dev) return `$env:PATH = $env:PATH + ';' + $env:LOCALAPPDATA + '\\${WINDOWS_RESOURCES}'; if (-not (Get-Command codync-host -ErrorAction SilentlyContinue)) { exit 127 }; codync-host ${report}`
  return `$env:CODYNC_HOME = $env:USERPROFILE + '\\.codync-dev'; $exe = $env:LOCALAPPDATA + '\\${WINDOWS_DEV_RESOURCES}\\codync-host.exe'; if (-not (Test-Path $exe)) { exit 127 }; & $exe ${report}`
}

/** The caller validates the port before constructing the remote shell command. */
export const remoteInfoCommand = (port: number, folder = '.codync', shell: RemoteShell = 'posix', prefix: string | null = null) => {
  // Only the fixed development folder is accepted; no arbitrary input enters this shell command.
  const dev = folder === '.codync-dev'
  switch (shell) {
    case 'cmd':
      return cmdInfoCommand(port, dev)
    case 'powershell':
      return powershellInfoCommand(port, dev)
    case 'posix':
      return prefix ? prefixedInfoCommand(port, prefix, dev) : posixInfoCommand(port, dev)
  }
}

const INSTALL_SCRIPT = 'https://raw.githubusercontent.com/leepokai/Codync/main/packaging/install.sh'
/** The service step prints this when linger is off and turning it on needs sudo (`SSH_LINGER_COMMAND`). */
export const LINGER_NEEDED = 'codync-linger-needed'

/** Install's two remote steps, in order: each its own SSH command, so the card can say which one runs. */
export const installSteps = [
  { kind: 'download', title: 'Installing codync-host…', timeout: 300_000 },
  { kind: 'service', title: 'Starting codync-host…', timeout: 120_000 },
] as const
export type InstallStep = typeof installSteps[number]['kind']

/**
 * POSIX only: Windows ships the host inside the desktop app, so there is nothing to install over SSH there.
 * The released host into `~/.local/bin` (where `remoteInfoCommand` looks), then its service on the profile's
 * validated port. Linux keeps a user's services running after logout only with linger, which usually needs
 * sudo: the service step tries without it and prints `LINGER_NEEDED` when that fails.
 */
export const remoteInstallCommand = (step: InstallStep, port: number) => step === 'download'
  // Read whole first: piped straight in, a failed download would be an empty script that "succeeds".
  ? `sh -lc 'script=$(curl -fsSL ${INSTALL_SCRIPT}) && printf "%s\\n" "$script" | CODYNC_BIN_DIR="$HOME/.local/bin" sh -s -- --host-only'`
  : `sh -lc 'PATH="$HOME/.local/bin:$PATH"; codync-host install --port ${port} && { [ "$(uname -s)" != Linux ] || [ "$(loginctl show-user "$(id -un)" -p Linger --value 2>/dev/null)" = yes ] || loginctl --no-ask-password enable-linger 2>/dev/null || echo ${LINGER_NEEDED}; }'`

/** Whether the service step said linger needs the user (`LINGER_NEEDED`). */
export const needsLinger = (stdout: string) => stdout.split(/\r?\n/).some((line) => line.trim() === LINGER_NEEDED)

/** The last lines an install printed, for the card: its errors (stderr) if any, without colors or progress redraws. */
export function installOutput(stdout: string, stderr: string, count = 6) {
  const lines = (text: string) => text.replace(/\x1b\[[0-9;]*[A-Za-z]/g, '').split(/\r\n|\r|\n/).map((l) => l.trimEnd()).filter(Boolean)
  const err = lines(stderr)
  return (err.length > 0 ? err : lines(stdout)).slice(-count).join('\n')
}

/** Codync's own known_hosts file in `dir`, this app's host data folder (`~/.codync`, or a development sandbox's). */
export const codyncKnownHosts = (dir: string) => `${dir.replaceAll('\\', '/')}/ssh_known_hosts`

export const knownHostsFiles = (h: string, dir = `${h}/.codync`) => [`${h.replaceAll('\\', '/')}/.ssh/known_hosts`, codyncKnownHosts(dir)]

const escapeRegExp = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')

/** `pkill -f` pattern for the tunnels that use `dir`'s known_hosts file: this copy's own, never another copy's. */
export const orphanTunnelPattern = (binary: string, dir: string) => `^${escapeRegExp(binary)} -N .*${escapeRegExp(codyncKnownHosts(dir))}`

export interface WindowsProcess { ProcessId: number; ExecutablePath: string | null; CommandLine: string | null }

/** Windows' `orphanTunnelPattern`: a native persistent ssh carrying `dir`'s exact quoted known_hosts file. */
export function ownsWindowsTunnel(candidate: WindowsProcess, binary: string, dir: string) {
  const { ProcessId: pid, ExecutablePath: path, CommandLine: command } = candidate
  if (!path || !command || !Number.isSafeInteger(pid) || pid <= 0) return false
  if (win32.normalize(path).toLowerCase() !== win32.normalize(binary).toLowerCase()) return false
  const marker = codyncKnownHosts(dir)
  return /\s-N\s+-T\s/.test(command) && command.includes('UserKnownHostsFile=') &&
    (command.includes(`\\"${marker}\\"`) || command.includes(`"${marker}"`))
}

/** ssh's config tokenizer splits `UserKnownHostsFile` on spaces, so each path carries literal quotes. */
export const hostKeyOptions = (h: string, dir?: string) => [
  '-o', 'UserKnownHostsFile=' + knownHostsFiles(h, dir).map((f) => `"${f}"`).join(' '),
  '-o', 'StrictHostKeyChecking=yes',
]

/** OpenSSH's hybrid ML-KEM key exchange (9.9+): a session recorded today stays sealed against a future quantum computer. */
export const PQ_KEX = 'mlkem768x25519-sha256'

/** Whether `ssh -Q kex` lists ML-KEM. Windows' built-in OpenSSH and older Linux ones don't, and reject a name they don't know. */
export const listsPqKex = (stdout: string) => stdout.split(/\r?\n/).some((line) => line.trim() === PQ_KEX)

const PQ_FIRST = [PQ_KEX, 'sntrup761x25519-sha512@openssh.com']

/**
 * The `KexAlgorithms` to sign in with when this ssh has ML-KEM (`pq`), else null: the post-quantum key exchanges
 * first (on macOS `/etc/ssh/crypto.conf` puts classical P-256 first, and the client's order decides), then the list
 * `ssh -G` resolved for the host. A command-line option replaces the config's own list, so that list is carried in
 * whole: a key exchange the user's config enables for an older server stays. `^` only when nothing was resolved.
 */
export function pqKexAlgorithms(pq: boolean, resolved: string | null): string | null {
  if (!pq) return null
  if (!resolved) return `^${PQ_FIRST.join(',')}`
  return [...PQ_FIRST, ...resolved.split(',').filter((k) => !PQ_FIRST.includes(k))].join(',')
}

/** Null keeps ssh's own choice (an ssh without ML-KEM rejects a name it doesn't know). */
export const kexOptions = (kex: string | null) => kex ? ['-o', `KexAlgorithms=${kex}`] : []

function targetOptions(p: SSHProfile) {
  const args: string[] = []
  if (p.port !== null) args.push('-p', String(p.port))
  if (p.identityFile !== null) args.push('-i', p.identityFile)
  if (p.user !== null) args.push('-l', p.user)
  return args
}

export const keyscanArguments = (r: Resolved) => ['-T', '5', '-p', String(r.port), '--', r.hostname]

/**
 * Like ssh-keyscan, but ssh itself files the key the host presents in `file` (accept-new) and stops at sign-in: no
 * config and no sign-in method, with the algorithms the connection resolved, so the key filed is the one it will check.
 */
export function presentedKeyArguments(r: Resolved, file: string) {
  const known = `"${file.replaceAll('\\', '/')}"`
  const algorithms = [['HostKeyAlgorithms', r.hostKeyAlgorithms], ['KexAlgorithms', r.kexAlgorithms]]
    .flatMap(([name, value]) => value ? ['-o', `${name}=${value}`] : [])
  return [
    '-F', 'none', '-T', '-o', 'BatchMode=yes', '-o', 'ConnectTimeout=5', '-o', 'PreferredAuthentications=none',
    '-o', 'StrictHostKeyChecking=accept-new', '-o', `UserKnownHostsFile=${known}`, '-o', `GlobalKnownHostsFile=${known}`,
    ...algorithms, '-p', String(r.port), '--', r.hostname,
  ]
}

export function resolveArguments(p: SSHProfile) {
  const args = ['-G']
  if (p.port !== null) args.push('-p', String(p.port))
  if (p.user !== null) args.push('-l', p.user)
  return [...args, '--', p.host]
}

/** One fixed remote command; only the validated port number goes into it. */
const commandArguments = (p: SSHProfile, h: string, kex: string | null, dir: string | undefined, command: string) => [
  '-T', '-o', 'BatchMode=yes', '-o', 'ConnectTimeout=10', '-o', 'ForwardAgent=no', '-o', 'ForwardX11=no',
  // One-shot probes and container bridges must stay in the process Codync spawned: a user's shared
  // master would survive outside that lifecycle, and killing a bridge child could tear unrelated channels down.
  '-S', 'none',
  ...kexOptions(kex), ...hostKeyOptions(h, dir), ...targetOptions(p),
  '--', p.host, command,
]

/** `kex`: `pqKexAlgorithms` for the host, required so no sign-in misses the post-quantum key exchange. */
export const probeArguments = (p: SSHProfile, h: string, kex: string | null, dir?: string) => commandArguments(p, h, kex, dir, REMOTE_PROBE)

export const infoArguments = (p: SSHProfile, h: string, kex: string | null, folder = '.codync', dir = `${h}/${folder}`, shell: RemoteShell = 'posix') =>
  commandArguments(p, h, kex, dir, remoteInfoCommand(p.remotePort, folder, shell, shell === 'posix' ? (p.hostCommandPrefix ?? null) : null))

export const installArguments = (p: SSHProfile, step: InstallStep, h: string, kex: string | null, dir?: string) =>
  commandArguments(p, h, kex, dir, remoteInstallCommand(step, p.remotePort))

export function bridgeArguments(p: SSHProfile, h: string, kex: string | null, folder = '.codync', dir = `${h}/${folder}`) {
  if (!p.hostCommandPrefix) throw new Error('bridgeArguments needs a host command prefix')
  return commandArguments(p, h, kex, dir, remoteBridgeCommand(p.remotePort, folder, p.hostCommandPrefix))
}

const persistentArguments = (h: string, kex: string | null, dir?: string) => [
  '-N', '-T', '-o', 'ExitOnForwardFailure=yes', '-o', 'ServerAliveInterval=15', '-o', 'ServerAliveCountMax=3',
  // A shared master owns the listener and lets this child exit. The app must own
  // its tunnel process to verify the listener and close the forward on disconnect.
  '-S', 'none',
  '-o', 'ForwardAgent=no', '-o', 'ForwardX11=no', '-o', 'BatchMode=yes',
  ...kexOptions(kex), ...hostKeyOptions(h, dir),
]

export const tunnelArguments = (p: SSHProfile, localPort: number, h: string, kex: string | null, dir?: string) => [
  ...persistentArguments(h, kex, dir),
  '-L', `127.0.0.1:${localPort}:127.0.0.1:${p.remotePort}`,
  ...targetOptions(p), '--', p.host,
]

/** The container bridge's liveness owner: no local forward, just the SSH connection whose drop reopens it. */
export const sentinelArguments = (p: SSHProfile, h: string, kex: string | null, dir?: string) => [
  ...persistentArguments(h, kex, dir),
  ...targetOptions(p), '--', p.host,
]
