import assert from 'node:assert/strict'
import { registerHooks } from 'node:module'
import { test } from 'node:test'

registerHooks({ resolve(specifier, context, nextResolve) {
  if (specifier.startsWith('@shared/')) return nextResolve(new URL(`../../shared/${specifier.slice(8)}.ts`, import.meta.url).href, context)
  return nextResolve(specifier, context)
} })

type Computer = import('@shared/models').Computer
type RemoteComputerInfo = import('@shared/ipc').RemoteComputerInfo
const { syncRemoteStores } = await import('./remote-stores.ts')
type HeldRemoteStores<S> = import('./remote-stores.ts').HeldRemoteStores<S>

class FakeStore {
  readonly computer: Computer
  constructor(computer: Computer) {
    this.computer = computer
  }
}

function host() {
  const stores = new Map<string, FakeStore>()
  const detached: string[] = []
  const attached: string[] = []
  return {
    computers: [] as Computer[],
    store: (id: string) => stores.get(id) ?? null,
    attach: (computer: Computer, store: FakeStore) => {
      attached.push(computer.id)
      stores.set(computer.id, store)
    },
    detach: (id: string) => {
      detached.push(id)
      stores.delete(id)
    },
    stores,
    detached,
    attached,
  }
}

const info = (id: string, signKey: string): RemoteComputerInfo =>
  ({ id, name: id, signKey, urls: [], cloud: null, boxKey: null, device: null }) as RemoteComputerInfo

test('a saved link attaches its computer once', () => {
  const app = host()
  const held: HeldRemoteStores<FakeStore> = new Map()
  const make = (c: Computer) => new FakeStore(c)
  syncRemoteStores([info('a', 'k1')], held, app, make)
  syncRemoteStores([info('a', 'k1')], held, app, make)
  assert.deepEqual(app.attached, ['a'])
})

test('forgetting a link detaches the store this hook attached', () => {
  const app = host()
  const held: HeldRemoteStores<FakeStore> = new Map()
  const make = (c: Computer) => new FakeStore(c)
  syncRemoteStores([info('a', 'k1')], held, app, make)
  syncRemoteStores([], held, app, make)
  assert.deepEqual(app.detached, ['a'])
  assert.equal(app.store('a'), null)
})

test('forgetting a link leaves a store another owner holds, as SSH does', () => {
  const app = host()
  const held: HeldRemoteStores<FakeStore> = new Map()
  const make = (c: Computer) => new FakeStore(c)
  syncRemoteStores([info('a', 'k1')], held, app, make)
  // SSH attached its own store for the same computer, replacing this hook's.
  const ssh = new FakeStore(app.computers[0]!)
  app.stores.set('a', ssh)
  syncRemoteStores([], held, app, make)
  assert.deepEqual(app.detached, [], 'the working tunnel is not removed with the forgotten link')
  assert.equal(app.store('a'), ssh)
})

test('a store another owner took over is replaced rather than trusted', () => {
  const app = host()
  const held: HeldRemoteStores<FakeStore> = new Map()
  const make = (c: Computer) => new FakeStore(c)
  syncRemoteStores([info('a', 'k1')], held, app, make)
  app.stores.set('a', new FakeStore(app.computers[0]!))
  syncRemoteStores([info('a', 'k1')], held, app, make)
  assert.deepEqual(app.attached, ['a', 'a'], 'the link is attached again over the other store')
  assert.equal(held.get('a')!.store, app.store('a'))
})

test('a new sign key re-attaches the computer', () => {
  const app = host()
  const held: HeldRemoteStores<FakeStore> = new Map()
  const make = (c: Computer) => new FakeStore(c)
  syncRemoteStores([info('a', 'k1')], held, app, make)
  syncRemoteStores([info('a', 'k2')], held, app, make)
  assert.equal(held.get('a')!.signKey, 'k2')
  assert.deepEqual(app.attached, ['a', 'a'])
})
