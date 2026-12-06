import assert from 'node:assert/strict'
import ts from 'typescript'
import { existsSync, readFileSync } from 'node:fs'
import { registerHooks } from 'node:module'
import { test } from 'node:test'
import type { Computer } from '@shared/models'
import type { SSHAttachment, SSHProfile } from '@shared/ssh'
import type { HostError } from '../client/host-client'
import type { HeldSSHStores, SSHStore } from './ssh-stores'

registerHooks({ resolve(specifier, context, nextResolve) {
  if (specifier.startsWith('@shared/')) return nextResolve(new URL(`../../shared/${specifier.slice(8)}.ts`, import.meta.url).href, context)
  if (specifier.startsWith('.') && context.parentURL && !/\.[a-z]+$/.test(specifier)) {
    const url = new URL(`${specifier}.ts`, context.parentURL)
    if (existsSync(url)) return nextResolve(url.href, context)
  }
  return nextResolve(specifier, context)
}, load(url, context, nextLoad) {
  if (url.endsWith('.ts')) return { format: 'module', shortCircuit: true, source: ts.transpileModule(readFileSync(new URL(url), 'utf8'), { compilerOptions: { target: ts.ScriptTarget.ESNext, module: ts.ModuleKind.ESNext } }).outputText }
  return nextLoad(url, context)
} })

const { syncSSHStores } = await import('./ssh-stores')
const { AwayTransport } = await import('../client/host-client')

class FakeStore implements SSHStore {
  restarts = 0
  computer: Computer
  constructor(computer: Computer) { this.computer = computer }
  updateComputer(change: (c: Computer) => Computer) { this.computer = change(this.computer) }
  restartStream() { this.restarts += 1 }
}

class FakeApp {
  computers: Computer[] = []
  stores = new Map<string, FakeStore>()
  store(id: string) { return this.stores.get(id) ?? null }
  attach(computer: Computer, store: FakeStore) { this.stores.set(computer.id, store); this.computers = [...this.computers.filter((c) => c.id !== computer.id), computer] }
  detach(id: string) { this.stores.delete(id); this.computers = this.computers.filter((c) => c.id !== id) }
}

const profile: SSHProfile = { id: 'p', host: 'mini.local', name: 'Mini', port: null, user: null, identityFile: null, remotePort: 19222, computerId: 'mini' }
const link = (port: number): SSHAttachment => ({ profileId: 'p', computer: { id: 'mini', name: 'Mini', signKey: 'k', boxKey: null }, baseURL: `http://127.0.0.1:${port}`, token: 't' })
const shown = (l: SSHAttachment | null) => new Map([['mini', { profile, link: l }]])

test('an SSH computer keeps one store through a reconnect and restarts its stream on each tunnel change', () => {
  const app = new FakeApp()
  const ours: HeldSSHStores<FakeStore> = new Map()
  const make = (c: Computer) => new FakeStore(c)
  syncSSHStores(shown(link(1)), ours, app, make)
  const store = app.store('mini')
  assert.ok(store)
  syncSSHStores(shown(link(1)), ours, app, make)
  assert.equal(store.restarts, 0, 'the same tunnel changes nothing')
  syncSSHStores(shown(null), ours, app, make)
  assert.equal(app.store('mini'), store, 'offline, the store and its bots stay')
  assert.equal(store.restarts, 1)
  assert.equal(ours.get('mini')?.link, null)
  syncSSHStores(shown(link(2)), ours, app, make)
  assert.equal(app.store('mini'), store)
  assert.equal(store.restarts, 2)
  assert.equal(ours.get('mini')?.link?.baseURL, 'http://127.0.0.1:2')
  syncSSHStores(new Map(), ours, app, make)
  assert.equal(app.store('mini'), null, 'disconnected or removed, it goes')
})

test('a computer another store has keeps that store while the tunnel is down, and is never detached by ours', () => {
  const app = new FakeApp()
  const theirs = new FakeStore({ id: 'mini', name: 'Mini', signKey: 'k', boxKey: null, urls: [], color: null, device: null })
  app.attach(theirs.computer, theirs)
  const ours: HeldSSHStores<FakeStore> = new Map()
  syncSSHStores(shown(null), ours, app, (c) => new FakeStore(c))
  assert.equal(app.store('mini'), theirs)
  assert.equal(ours.size, 0)
  syncSSHStores(new Map(), ours, app, (c) => new FakeStore(c))
  assert.equal(app.store('mini'), theirs)
})

test('an away SSH computer fails every call and stream as unreachable', async () => {
  const away = new AwayTransport()
  await assert.rejects(away.call(), (e: HostError) => e.isTransient)
  const ended = await new Promise<HostError | null>((resolve) => { away.stream('/events', () => {}, resolve) })
  assert.equal(ended?.isTransient, true)
})
