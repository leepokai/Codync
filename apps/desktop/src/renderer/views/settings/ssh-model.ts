import { useEffect } from 'react'
import type { SSHConfigHosts, SSHState } from '@shared/ssh'
import { sshComputers } from '@shared/ssh-startup'
import { AwayTransport, LoopbackTransport } from '../../client/host-client'
import { Observable, useModel } from '../../lib/observable'
import type { AppModel } from '../../store/app-model'
import { BotStore } from '../../store/bot-store'
import { syncSSHStores, type HeldSSHStores } from '../../store/ssh-stores'

/** The main process's SSH computers, mirrored for views. */
class SSHModel extends Observable {
  state: SSHState = { profiles: [], status: {}, attachments: [], needsLinger: [] }
  /** `~/.ssh/config`'s hosts and whether the user allowed reading it; null until known. */
  config: SSHConfigHosts | null = null
  private started = false
  /** Profiles installed from here: their computer joins the account once it's up (installing shows the intent). */
  private joining = new Set<string>()

  start() {
    if (this.started) return
    this.started = true
    window.codync.ssh.onChange((s) => this.apply(s))
    void window.codync.ssh.state().then((s) => this.apply(s))
  }

  private apply(s: SSHState) {
    this.state = s
    this.changed()
  }

  /** Re-reads the hosts on each visit to Computers, so ones added to the config since show up. */
  async loadConfig() {
    this.applyConfig(await window.codync.ssh.configHosts())
  }

  async answerConfig(access: 'allowed' | 'denied') {
    this.applyConfig(await window.codync.ssh.setConfigAccess(access))
  }

  private applyConfig(c: SSHConfigHosts) {
    this.config = c
    this.changed()
  }

  /** Config hosts that aren't SSH computers yet. */
  get newConfigHosts() {
    const added = new Set(this.state.profiles.map((p) => p.host))
    return (this.config?.hosts ?? []).filter((h) => !added.has(h.alias))
  }

  install(id: string) {
    this.joining.add(id)
    window.codync.ssh.install(id)
  }

  /** Whether the computer attached through `profileId` was installed from here; true once. */
  takeInstalled(profileId: string) {
    return this.joining.delete(profileId)
  }

  status(id: string) {
    return this.state.status[id] ?? { kind: 'idle' as const }
  }

  isSSH(computerId: string) {
    return sshComputers(this.state).has(computerId)
  }
}

export const ssh = new SSHModel()

export function useSSH() {
  useEffect(() => ssh.start(), [])
  return useModel(ssh)
}

/**
 * Lists each SSH computer (`sshComputers`) in the window's model as a loopback store: through its tunnel while that's
 * up, offline while it reconnects (the store and its bots stay, as an account computer's do when it goes away), and
 * gone once it's disconnected or removed. Call once, from ChatWindow.
 */
export function useSSHAttachments(app: AppModel) {
  useEffect(() => {
    ssh.start()
    const ours: HeldSSHStores<BotStore> = new Map()
    const sync = () => {
      const shown = sshComputers(ssh.state)
      syncSSHStores(shown, ours, app, (computer) => new BotStore(computer, true, () => {
        const tunnel = ours.get(computer.id)?.link
        return tunnel ? new LoopbackTransport(tunnel.baseURL, tunnel.token) : new AwayTransport()
      }))
      for (const [id, { link }] of shown) {
        const store = ours.get(id)?.store
        if (link && store && ssh.takeInstalled(link.profileId)) void app.cloud.joinAfterInstall(store)
      }
    }
    sync()
    const off = ssh.subscribe(sync)
    return () => {
      off()
      for (const [id, { store }] of ours) if (app.store(id) === store) app.detach(id)
    }
  }, [app])
}
