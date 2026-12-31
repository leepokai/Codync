import { execFileSync, spawn } from 'node:child_process'
import { chmodSync, existsSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { connect, createServer, type Server, type Socket } from 'node:net'
import { tmpdir, userInfo } from 'node:os'
import { join } from 'node:path'
import type { SSHProfile } from '../src/shared/ssh.ts'
import { hostBinary } from './sandbox.ts'
import { secondHost } from './second-host.ts'

const SSHD = '/usr/sbin/sshd'

/** Why `sshComputer` can't run on this computer, or null. */
export const noSSHD = () => process.platform !== 'win32' && existsSync(SSHD) ? null : `No ${SSHD} on this computer.`

/** A local TCP link the test can slow down, silence and cut. */
class Link {
  /** How long each way takes, in ms. */
  delay = 0
  /** Takes connections and what is sent, and answers nothing. */
  silent = false
  readonly open = new Set<Socket>()
  private server: Server

  constructor(target: () => number) {
    this.server = createServer((client) => {
      this.track(client)
      if (this.silent) return void client.resume()
      const upstream = connect(target(), '127.0.0.1')
      this.track(upstream)
      this.carry(client, upstream)
      this.carry(upstream, client)
    })
  }

  listen() {
    return new Promise<number>((done) => this.server.listen(0, '127.0.0.1', () => done((this.server.address() as { port: number }).port)))
  }

  /** Drops what is connected and refuses what comes. */
  cut() {
    this.server.close()
    for (const socket of this.open) socket.destroy()
  }

  private track(socket: Socket) {
    this.open.add(socket)
    socket.on('close', () => this.open.delete(socket))
    socket.on('error', () => {})
  }

  private carry(from: Socket, to: Socket) {
    // sleep-ok: the link's latency is what the test simulates
    from.on('data', (data) => setTimeout(() => to.write(data), this.delay))
    from.on('close', () => setTimeout(() => to.destroy(), this.delay)) // sleep-ok: the same latency
  }
}

/**
 * An SSH computer of the test's own: an sshd run by this user on a free port, with its own keys, in front of a second
 * host. `road` is the link to its sshd, `door` the one from there to its host's port, so a test can slow or silence
 * either. It stands in for a slow network or a jump host; nothing in ~/.ssh or the system's Remote Login is touched.
 */
export async function sshComputer(id: string) {
  const host = await secondHost(hostBinary())
  const dir = mkdtempSync(join(tmpdir(), 'codync-e2e-sshd-'))
  const file = (name: string) => join(dir, name)
  for (const key of ['host_key', 'user_key']) execFileSync('/usr/bin/ssh-keygen', ['-q', '-t', 'ed25519', '-N', '', '-f', file(key)])
  // The app asks for the installed Codync Dev's identity: this computer's own host answers instead, and any shell probe
  // comes back unexpanded, as a POSIX shell returns it.
  writeFileSync(file('command.sh'), `#!/bin/sh
case "$SSH_ORIGINAL_COMMAND" in
  *"info --json"*) CODYNC_HOME='${host.home}' exec '${hostBinary()}' info --json --port ${host.port} ;;
  *) echo '%OS%' '$env:OS' ;;
esac
`)
  chmodSync(file('command.sh'), 0o700)
  let sshdPort = 0
  const road = new Link(() => sshdPort)
  const door = new Link(() => host.port)
  const [port, remotePort] = [await road.listen(), await door.listen()]
  const free = new Link(() => 0)
  sshdPort = await free.listen()
  free.cut()
  writeFileSync(file('sshd_config'), `ListenAddress 127.0.0.1:${sshdPort}
HostKey "${file('host_key')}"
AuthorizedKeysFile "${file('user_key.pub')}"
PidFile none
UsePAM no
StrictModes no
PasswordAuthentication no
KbdInteractiveAuthentication no
MaxAuthTries 50
ForceCommand "${file('command.sh')}"
`)
  const sshd = spawn(SSHD, ['-D', '-e', '-f', file('sshd_config')], { stdio: 'ignore' })
  const profile: SSHProfile = { id, host: '127.0.0.1', port, user: userInfo().username, identityFile: file('user_key'), remotePort, computerId: null, name: 'E2E slow link' }
  return {
    profile, road, door,
    answers: host.answers,
    stop: async () => {
      road.cut()
      door.cut()
      sshd.kill()
      await host.stop()
      rmSync(dir, { recursive: true, force: true })
    },
  }
}
