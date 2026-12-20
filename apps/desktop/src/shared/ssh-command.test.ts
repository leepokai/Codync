import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { chmodSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { PQ_KEX, infoArguments, kexOptions, pqKexAlgorithms, orphanTunnelPattern, remoteInfoCommand, resolveArguments, tunnelArguments } from '../main/ssh-command.ts'
import { signInKex } from '../main/ssh-process.ts'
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
  test(`managed tunnels own their connection with ControlMaster ${master}`, { skip: process.platform === 'win32' }, () => {
    withConfig(master, (config, home) => {
      const values = resolved(config, tunnelArguments(profile, 19333, home, null))
      // OpenSSH omits ControlPath entirely for -S none; there is no master to reuse.
      assert.equal(values.get('controlpath'), undefined)
      assert.equal(values.get('hostname'), '192.0.2.1')
      assert.equal(values.get('user'), 'test-user')
      assert.equal(values.get('port'), '2222')
      assert.equal(values.get('forwardagent'), 'no')
      assert.equal(values.get('forwardx11'), 'no')
      assert.equal(values.get('stricthostkeychecking'), 'true')
      assert.equal(values.get('exitonforwardfailure'), 'yes')
      assert.equal(values.get('batchmode'), 'yes')
      assert.equal(values.get('localforward')?.replace(/[\[\]]/g, ''), '127.0.0.1:19333 127.0.0.1:19222')
      assert.ok(values.get('userknownhostsfile')?.includes(`${home}/.ssh/known_hosts`))
      assert.ok(values.get('userknownhostsfile')?.includes(`${home}/.codync/ssh_known_hosts`))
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

test('the post-quantum key exchanges this ssh has go first, best first, and no other name is added', () => {
  const sntrup = 'sntrup761x25519-sha512@openssh.com'
  // OpenSSH 9.9+, 8.9 (which puts classical X25519 first by itself) and one with neither.
  const both = `curve25519-sha256\n${sntrup}\n${PQ_KEX}\n`
  const older = `ecdh-sha2-nistp256\r\ncurve25519-sha256\r\n${sntrup}\r\n`
  const neither = 'curve25519-sha256\nmlkem768nistp256-sha256\n'
  assert.equal(pqKexAlgorithms(both, null), `^${PQ_KEX},${sntrup}`)
  assert.equal(pqKexAlgorithms(both, `curve25519-sha256,${PQ_KEX},diffie-hellman-group14-sha1`),
    `${PQ_KEX},${sntrup},curve25519-sha256,diffie-hellman-group14-sha1`)
  assert.equal(pqKexAlgorithms(older, null), `^${sntrup}`)
  assert.equal(pqKexAlgorithms(older, `ecdh-sha2-nistp256,curve25519-sha256,${sntrup}`), `${sntrup},ecdh-sha2-nistp256,curve25519-sha256`)
  assert.equal(pqKexAlgorithms(neither, 'curve25519-sha256'), null)
  assert.equal(pqKexAlgorithms('', null), null)
  assert.deepEqual(kexOptions(null), [])
  for (const args of [tunnelArguments(profile, 19333, '/Users/me', null), infoArguments(profile, '/Users/me', null)]) {
    assert.ok(!args.some((a) => a.startsWith('KexAlgorithms=')), args.join(' '))
  }
})

test('an ssh that did not say which key exchanges it has is asked again at the next sign-in', async () => {
  const gaps: string[] = []
  let asked = 0
  const answers = [{ status: -1, stdout: '' }, { status: 0, stdout: `${PQ_KEX}\n` }]
  const signIn = () => signInKex(null, (reason) => gaps.push(reason), () => Promise.resolve({ ...answers[asked++]!, stderr: '' }))
  assert.equal(await signIn(), null)
  assert.equal(await signIn(), `^${PQ_KEX}`)
  assert.equal(await signIn(), `^${PQ_KEX}`)
  assert.equal(asked, 2)
  assert.deepEqual(gaps, ['unanswered'])
})

// A host's own `KexAlgorithms` (a plain list, or `+` an old one for an appliance) stays behind the PQ ones.
for (const hostLines of ['', '  KexAlgorithms diffie-hellman-group14-sha1\n', '  KexAlgorithms +diffie-hellman-group14-sha1\n']) {
  test(`the PQ key exchange leads every connection with ${JSON.stringify(hostLines.trim())}`, { skip: process.platform === 'win32' }, () => {
    const ssh = spawnSync('/usr/bin/ssh', ['-Q', 'kex'], { encoding: 'utf8' })
    const pq = [PQ_KEX, 'sntrup761x25519-sha512@openssh.com'].filter((k) => ssh.stdout.split('\n').includes(k))
    if (pq.length === 0) return
    withConfig('auto', (config, home) => {
      const own = resolved(config, resolveArguments(profile)).get('kexalgorithms') ?? null
      const kex = pqKexAlgorithms(ssh.stdout, own)
      for (const args of [tunnelArguments(profile, 19333, home, kex), infoArguments(profile, home, kex)]) {
        const list = resolved(config, args).get('kexalgorithms')?.split(',') ?? []
        assert.deepEqual(list.slice(0, pq.length), pq)
        for (const k of own?.split(',') ?? []) assert.ok(list.includes(k), `${k} kept`)
      }
    }, hostLines)
  })
}

test('the PQ option keeps leftover tunnels recognizable', () => {
  // It sits after `-N -T`, so this copy still recognizes its own leftover tunnels.
  const tunnel = ['/usr/bin/ssh', ...tunnelArguments(profile, 19333, '/Users/me', pqKexAlgorithms(PQ_KEX, null), '/Users/me/.codync')].join(' ')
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
