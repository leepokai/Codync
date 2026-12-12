import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { chmodSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { PQ_KEX, bridgeArguments, infoArguments, kexOptions, listsPqKex, pqKexAlgorithms, orphanTunnelPattern, remoteBridgeCommand, remoteInfoCommand, resolveArguments, sentinelArguments, tunnelArguments } from '../main/ssh-command.ts'
import type { SSHProfile } from './ssh.ts'
import { readInfo } from '../main/ssh-parse.ts'

// Remap absolute installation directories into an isolated filesystem fixture. Run the
// command inside sh -c so the machine's login scripts cannot supply an installed host.
const locations = [
  '/custom/bin',
  '/opt/homebrew/bin',
  '/usr/local/bin',
  '/home/linuxbrew/.linuxbrew/bin',
  '/user home/.local/bin',
  '/Applications/Codync.app/Contents/Resources',
]

function probe(installed: string[]) {
  const root = mkdtempSync(join(tmpdir(), 'codync-ssh-'))
  try {
    for (const location of installed) {
      const directory = join(root, location)
      mkdirSync(directory, { recursive: true })
      const binary = join(directory, 'codync-host')
      writeFileSync(binary, '#!/bin/sh\nprintf "%s\\n" "$0" "$@"\n')
      chmodSync(binary, 0o755)
    }
    const command = remoteInfoCommand(19222)
      .replace(/^sh -lc '/, '').replace(/'$/, '')
      .replace(/:(\/[^:"]+)/g, (_, path: string) => `:${root}${path}`)
    const result = spawnSync('/bin/sh', ['-c', command], {
      encoding: 'utf8',
      env: { HOME: join(root, 'user home'), PATH: join(root, 'custom/bin') },
    })
    return { status: result.status, lines: result.stdout.trim().split('\n'), root }
  } finally {
    rmSync(root, { recursive: true, force: true })
  }
}

for (const location of locations) {
  test(`SSH finds a host installed in ${location}`, { skip: process.platform === 'win32' }, () => {
    const result = probe([location])
    assert.equal(result.status, 0)
    assert.deepEqual(result.lines, [join(result.root, location, 'codync-host'), 'info', '--json', '--port', '19222'])
  })
}

test('SSH preserves the host selected by the remote PATH', { skip: process.platform === 'win32' }, () => {
  const result = probe(locations)
  assert.equal(result.status, 0)
  assert.equal(result.lines[0], join(result.root, 'custom/bin/codync-host'))
})

test('SSH reports command not found when no installation is reachable', { skip: process.platform === 'win32' }, () => {
  assert.equal(probe([]).status, 127)
})

// A host inside a container: the SSH computer's own PATH has no codync-host, and the probe still
// reaches it through the profile's prefix. `docker` here is a fixture that runs the command in the
// "container" (a second root), like `docker exec -i codync` would.
test('SSH probes a host inside a container through the command prefix', { skip: process.platform === 'win32' }, () => {
  const root = mkdtempSync(join(tmpdir(), 'codync-docker-ssh-'))
  try {
    const containerHome = join(root, 'container home')
    mkdirSync(join(containerHome, '.local/bin'), { recursive: true })
    writeFileSync(join(containerHome, '.local/bin/codync-host'), '#!/bin/sh\nprintf "%s\\n" "inside-container" "$@"\n')
    chmodSync(join(containerHome, '.local/bin/codync-host'), 0o755)
    mkdirSync(join(root, 'bin'), { recursive: true })
    // `docker exec -i codync <words>` runs the words in the container. Its non-login PATH does not
    // carry the supported user-install folder; the probed command must add it inside the container.
    writeFileSync(join(root, 'bin/docker'), `#!/bin/sh\n[ "$1" = exec ] || exit 2\n[ "$2" = -i ] && shift\n[ "$2" = codync ] || exit 2\nshift 2\nPATH="/usr/bin:/bin"\nHOME="${containerHome}"\nexport PATH HOME\nexec "$@"\n`)
    chmodSync(join(root, 'bin/docker'), 0o755)
    const command = remoteInfoCommand(19222, '.codync', 'posix', 'docker exec -i codync')
      .replace(/^sh -lc '/, '').replace(/'$/, '')
    const result = spawnSync('/bin/sh', ['-c', command], {
      encoding: 'utf8',
      env: { HOME: join(root, 'outer home'), PATH: join(root, 'bin') },
    })
    assert.equal(result.status, 0, result.stderr)
    assert.deepEqual(result.stdout.trim().split('\n'), ['inside-container', 'info', '--json', '--port', '19222'])
  } finally {
    rmSync(root, { recursive: true, force: true })
  }
})

test('development SSH keeps its dev host and data identity inside a container', { skip: process.platform === 'win32' }, () => {
  const root = mkdtempSync(join(tmpdir(), 'codync-dev-docker-ssh-'))
  try {
    const container = join(root, 'container')
    const containerHome = join(root, 'container home')
    const outerHome = join(root, 'outer home')
    mkdirSync(join(container, 'usr/bin'), { recursive: true })
    mkdirSync(join(containerHome, '.local/bin'), { recursive: true })
    const devHost = join(containerHome, '.local/bin/codync-dev-host')
    writeFileSync(devHost, '#!/bin/sh\nprintf "%s\\n" "$0" "$CODYNC_HOME" "$HOME" "$*"\n')
    chmodSync(devHost, 0o755)
    mkdirSync(join(root, 'bin'), { recursive: true })
    writeFileSync(join(root, 'bin/docker'), `#!/bin/sh
[ "$1" = exec ] || exit 2
[ "$2" = -i ] && shift
[ "$2" = codync ] || exit 2
shift 2
PATH="${container}/usr/bin:/usr/bin:/bin"
HOME="${containerHome}"
export PATH HOME
exec "$@"
`)
    chmodSync(join(root, 'bin/docker'), 0o755)
    const command = remoteInfoCommand(19223, '.codync-dev', 'posix', 'docker exec -i codync')
      .replace(/^sh -lc '/, '').replace(/'$/, '')
    const result = spawnSync('/bin/sh', ['-c', command], {
      encoding: 'utf8',
      env: { HOME: outerHome, PATH: join(root, 'bin') },
    })
    assert.equal(result.status, 0, result.stderr)
    assert.deepEqual(result.stdout.trim().split('\n'), [devHost, join(containerHome, '.codync-dev'), containerHome, 'info --json --port 19223'])
  } finally {
    rmSync(root, { recursive: true, force: true })
  }
})

test('a command prefix never reaches Windows shells or the unprefixed probe', () => {
  assert.equal(remoteInfoCommand(19222), remoteInfoCommand(19222, '.codync', 'posix', null))
  for (const shell of ['cmd', 'powershell'] as const) {
    assert.equal(remoteInfoCommand(19222, '.codync', shell), remoteInfoCommand(19222, '.codync', shell, 'docker exec -i codync'))
  }
  assert.ok(remoteInfoCommand(19222, '.codync', 'posix', 'docker exec -i codync').includes('docker exec -i codync sh -c'))
  assert.ok(remoteInfoCommand(19222, '.codync', 'posix', 'docker exec -i codync').includes('exec codync-host info'))
  assert.ok(remoteInfoCommand(19222, '.codync-dev', 'posix', 'docker exec -i codync').includes(String.raw`\$HOME/.codync-dev`))
})

test('the container bridge is one stdio exec, with a separate connection sentinel', () => {
  const prefixed = { ...profile, hostCommandPrefix: 'docker exec -i codync' }
  const command = remoteBridgeCommand(19222, '.codync', 'docker exec -i codync')
  assert.ok(command.includes('docker exec -i codync sh -c'))
  assert.ok(command.includes('exec codync-host bridge --port 19222'))
  const args = bridgeArguments(prefixed, '/Users/me', null)
  assert.equal(args.at(-1), command)
  assert.ok(!args.includes('-N'))
  assert.ok(!args.includes('-L'))
  const sentinel = sentinelArguments(prefixed, '/Users/me', null)
  assert.ok(sentinel.includes('-N'))
  assert.ok(!sentinel.includes('-L'))
  assert.throws(() => bridgeArguments(profile, '/Users/me', null), /host command prefix/)
})

for (const installed of ['mac', 'linux', 'production-only'] as const) {
  test(`development SSH uses only its own host with ${installed} installed`, { skip: process.platform === 'win32' }, () => {
    const root = mkdtempSync(join(tmpdir(), 'codync-dev-ssh-'))
    try {
      const home = join(root, 'user home')
      const mac = join(root, 'Applications/Codync Dev.app/Contents/Resources/codync-host')
      const linux = join(home, '.local/bin/codync-dev-host')
      const prod = join(home, '.local/bin/codync-host')
      for (const bin of [prod, ...(installed === 'mac' ? [mac] : installed === 'linux' ? [linux] : [])]) {
        mkdirSync(join(bin, '..'), { recursive: true })
        writeFileSync(bin, '#!/bin/sh\nprintf "%s\\n" "$0" "$CODYNC_HOME" "$@"\n')
        chmodSync(bin, 0o755)
      }
      const command = remoteInfoCommand(19223, '.codync-dev')
        .replace(/^sh -lc '/, '').replace(/'$/, '')
        .replaceAll('/Applications/', `${root}/Applications/`)
      const result = spawnSync('/bin/sh', ['-c', command], {
        encoding: 'utf8', env: { HOME: home, PATH: join(home, '.local/bin') },
      })
      assert.equal(result.status, installed === 'production-only' ? 127 : 0)
      if (installed !== 'production-only') {
        assert.deepEqual(result.stdout.trim().split('\n'), [installed === 'mac' ? mac : linux, join(home, '.codync-dev'), 'info', '--json', '--port', '19223'])
      }
    } finally {
      rmSync(root, { recursive: true, force: true })
    }
  })
}

const profile: SSHProfile = {
  id: 'test', host: 'test-mini', user: null, port: null, identityFile: null,
  remotePort: 19222, computerId: null, name: 'Test mini',
}

/** `hostLines`: more settings for `test-mini`, each line indented. */
function withConfig(master: string, run: (config: string, home: string) => void, hostLines = '') {
  const root = mkdtempSync(join(tmpdir(), 'codync-ssh-config-'))
  try {
    const config = join(root, 'config')
    writeFileSync(config, `Host test-mini
  HostName 192.0.2.1
  User test-user
  Port 2222
${hostLines}Host *
  ControlMaster ${master}
  ControlPath ${root}/master-%C
  ControlPersist 4h
  ForwardAgent yes
  ForwardX11 yes
  StrictHostKeyChecking no
`)
    run(config, join(root, 'user home'))
  } finally {
    rmSync(root, { recursive: true, force: true })
  }
}

function resolved(config: string, args: string[]) {
  const result = spawnSync('/usr/bin/ssh', ['-G', '-F', config, ...args], { encoding: 'utf8' })
  assert.equal(result.status, 0, result.stderr)
  return new Map(result.stdout.trim().split('\n').map((line) => {
    const at = line.indexOf(' ')
    return [line.slice(0, at), line.slice(at + 1)]
  }))
}

for (const master of ['no', 'auto', 'yes', 'autoask']) {
  test(`managed SSH processes own their connection with ControlMaster ${master}`, { skip: process.platform === 'win32' }, () => {
    withConfig(master, (config, home) => {
      const prefixed = { ...profile, hostCommandPrefix: 'docker exec -i codync' }
      const commands: [string, string[]][] = [
        ['tunnel', tunnelArguments(profile, 19333, home, null)],
        ['sentinel', sentinelArguments(prefixed, home, null)],
        ['info', infoArguments(profile, home, null)],
        ['bridge', bridgeArguments(prefixed, home, null)],
      ]
      for (const [kind, args] of commands) {
        const values = resolved(config, args)
        // OpenSSH omits ControlPath entirely for -S none; there is no master to reuse.
        assert.equal(values.get('controlpath'), undefined, kind)
        assert.equal(values.get('hostname'), '192.0.2.1', kind)
        assert.equal(values.get('user'), 'test-user', kind)
        assert.equal(values.get('port'), '2222', kind)
        assert.equal(values.get('forwardagent'), 'no', kind)
        assert.equal(values.get('forwardx11'), 'no', kind)
        assert.equal(values.get('stricthostkeychecking'), 'true', kind)
        assert.equal(values.get('batchmode'), 'yes', kind)
        assert.ok(values.get('userknownhostsfile')?.includes(`${home}/.ssh/known_hosts`), kind)
        assert.ok(values.get('userknownhostsfile')?.includes(`${home}/.codync/ssh_known_hosts`), kind)
        if (kind === 'tunnel' || kind === 'sentinel') assert.equal(values.get('exitonforwardfailure'), 'yes', kind)
        if (kind === 'tunnel') assert.equal(values.get('localforward')?.replace(/[\[\]]/g, ''), '127.0.0.1:19333 127.0.0.1:19222')
      }
    })
  })
}

for (const kind of ['info', 'tunnel', 'resolve'] as const) {
  test(`${kind} honors explicit user and port overrides`, { skip: process.platform === 'win32' }, () => {
    withConfig('auto', (config, home) => {
      mkdirSync(home)
      const key = join(home, 'key with spaces')
      writeFileSync(key, '')
      const overridden = { ...profile, user: 'override', port: 2201, remotePort: 19444, identityFile: key }
      const args = kind === 'info' ? infoArguments(overridden, home, null)
        : kind === 'tunnel' ? tunnelArguments(overridden, 19555, home, null) : resolveArguments(overridden)
      const values = resolved(config, args)
      assert.equal(values.get('user'), 'override')
      assert.equal(values.get('port'), '2201')
      assert.equal(values.get('hostname'), '192.0.2.1')
      if (kind !== 'resolve') assert.equal(values.get('identityfile'), key)
      if (kind === 'tunnel') assert.equal(values.get('localforward')?.replace(/[\[\]]/g, ''), '127.0.0.1:19555 127.0.0.1:19444')
      if (kind === 'info') assert.match(args.at(-1)!, /info --json --port 19444/)
    })
  })
}

for (const [preferred, fallback] of [
  ['/opt/homebrew/bin', '/Applications/Codync.app/Contents/Resources'],
]) {
  test(`SSH prefers ${preferred} over ${fallback}`, { skip: process.platform === 'win32' }, () => {
    const result = probe([preferred, fallback])
    assert.equal(result.status, 0)
    assert.equal(result.lines[0], join(result.root, preferred, 'codync-host'))
  })
}

test('each copy of the app clears only its own leftover tunnels', () => {
  const tunnel = (dir: string) => ['/usr/bin/ssh', ...tunnelArguments(profile, 19333, '/Users/me', null, dir)].join(' ')
  const dev = new RegExp(orphanTunnelPattern('/usr/bin/ssh', '/Users/me/.codync-dev'))
  assert.match(tunnel('/Users/me/.codync-dev'), dev)
  assert.doesNotMatch(tunnel('/Users/me/.codync-dev-feat-x'), dev)
  assert.doesNotMatch(tunnel('/Users/me/xcodync-dev'), dev)
  assert.doesNotMatch(tunnel('/Users/me/.codync-dev'), new RegExp(orphanTunnelPattern('/usr/bin/ssh', '/Users/me/.codync-dev-feat-x')))
})

test('ML-KEM goes first only when this ssh lists it', () => {
  assert.equal(listsPqKex('curve25519-sha256\nsntrup761x25519-sha512\nmlkem768x25519-sha256\n'), true)
  assert.equal(listsPqKex('curve25519-sha256\r\nmlkem768nistp256-sha256\r\n'), false)
  assert.equal(pqKexAlgorithms(false, 'curve25519-sha256'), null)
  assert.equal(pqKexAlgorithms(true, null), `^${PQ_KEX},sntrup761x25519-sha512@openssh.com`)
  assert.equal(pqKexAlgorithms(true, `curve25519-sha256,${PQ_KEX},diffie-hellman-group14-sha1`),
    `${PQ_KEX},sntrup761x25519-sha512@openssh.com,curve25519-sha256,diffie-hellman-group14-sha1`)
  assert.deepEqual(kexOptions(null), [])
  for (const args of [tunnelArguments(profile, 19333, '/Users/me', null), infoArguments(profile, '/Users/me', null)]) {
    assert.ok(!args.some((a) => a.startsWith('KexAlgorithms=')), args.join(' '))
  }
})

// A host's own `KexAlgorithms` (a plain list, or `+` an old one for an appliance) stays behind the PQ ones.
for (const hostLines of ['', '  KexAlgorithms diffie-hellman-group14-sha1\n', '  KexAlgorithms +diffie-hellman-group14-sha1\n']) {
  test(`the PQ key exchange leads every connection with ${JSON.stringify(hostLines.trim())}`, { skip: process.platform === 'win32' }, () => {
    const ssh = spawnSync('/usr/bin/ssh', ['-Q', 'kex'], { encoding: 'utf8' })
    if (!listsPqKex(ssh.stdout)) return
    withConfig('auto', (config, home) => {
      const own = resolved(config, resolveArguments(profile)).get('kexalgorithms') ?? null
      const kex = pqKexAlgorithms(true, own)
      for (const args of [tunnelArguments(profile, 19333, home, kex), infoArguments(profile, home, kex)]) {
        const list = resolved(config, args).get('kexalgorithms')?.split(',') ?? []
        assert.deepEqual(list.slice(0, 2), [PQ_KEX, 'sntrup761x25519-sha512@openssh.com'])
        for (const k of own?.split(',') ?? []) assert.ok(list.includes(k), `${k} kept`)
      }
    }, hostLines)
  })
}

test('the PQ option keeps leftover tunnels recognizable', () => {
  // It sits after `-N -T`, so this copy still recognizes its own leftover tunnels.
  const tunnel = ['/usr/bin/ssh', ...tunnelArguments(profile, 19333, '/Users/me', pqKexAlgorithms(true, null), '/Users/me/.codync')].join(' ')
  assert.match(tunnel, new RegExp(orphanTunnelPattern('/usr/bin/ssh', '/Users/me/.codync')))
})

test('a hung or unstartable ssh reads as an unreachable computer, never a missing host', () => {
  const info = JSON.stringify({ name: 'Mini', computerId: 'c', signKey: 'k', token: 't', running: true })
  for (const remembered of [false, true]) {
    assert.equal(readInfo(-1, '', remembered).kind, 'unreachable')
    assert.equal(readInfo(0, info, remembered).kind, 'info')
  }
  assert.equal(readInfo(127, '', false).kind, 'notInstalled')
  assert.equal(readInfo(0, '', false).kind, 'notInstalled')
  assert.equal(readInfo(1, 'boom', false).kind, 'noIdentity')
})

test('a computer that connected before is retried, never shown as one without the host', () => {
  for (const [status, stdout] of [[127, ''], [0, ''], [1, 'boom']] as const) assert.equal(readInfo(status, stdout, true).kind, 'hostMissing')
})
