// Loaded into the running window by e2e/cloud-update-stall.spec.ts (through the dev server): a real BotMirror for a
// Codync Cloud computer behind this app, whose update never lands (#802), a state a sandbox never reaches. The wait is
// cut from 10 minutes to `waitMs`; everything else (the mirror's states, the card, the status line) is the app's own.
import type { Computer } from '../src/shared/models'
import { CloudUpdateWait } from '../src/renderer/lib/host-update'
import type { AppModel } from '../src/renderer/store/app-model'
import { BotMirror } from '../src/renderer/store/bot-mirror'
import type { BotStore } from '../src/renderer/store/bot-store'
import { AppContext, StoreContext } from '../src/renderer/store/context'
import { Observable, useModel } from '../src/renderer/lib/observable'
import { UpdateNeededCard } from '../src/renderer/views/UpdateNeededCard'
import { mountOverlay } from './overlay'

/** The fields of the mirror this fixture moves by hand, as the transport would. */
interface Driven {
  hostVersion: { version: string }
  connection: { kind: string }
  cloudUpdateStalled: boolean
  cloudUpdateWait: CloudUpdateWait
  changed(): void
}

function Status({ mirror }: { mirror: BotMirror }) {
  useModel(mirror)
  return <div className="e2e-cloud-status">{mirror.connectionLabel}</div>
}

class FakeApp extends Observable {
  local = {}
  host = { dev: true }
}

let mirror: BotMirror | null = null

export function mount(waitMs: number) {
  const m = new BotMirror({ id: 'e2e-cloud-stall', name: 'Cloud' } as unknown as Computer, false,
    () => { throw new Error('no transport in this fixture') }, '9.0.0', 'e2e-cloud-stall')
  const driven = m as unknown as Driven
  driven.cloudUpdateWait.stop()
  driven.cloudUpdateWait = new CloudUpdateWait((stalled) => {
    if (stalled === driven.cloudUpdateStalled) return
    driven.cloudUpdateStalled = stalled
    driven.changed()
  }, waitMs)
  m.setCloudHosting({ provider: 'e2e', providerName: 'E2E', region: 'here', state: 'running' })
  driven.connection = { kind: 'online' }
  mirror = m
  setHost('2.0.0')
  return mountOverlay('e2e-cloud-stall', (
    <AppContext.Provider value={new FakeApp() as unknown as AppModel}>
      <StoreContext.Provider value={m as unknown as BotStore}>
        <UpdateNeededCard />
        <Status mirror={m} />
      </StoreContext.Provider>
    </AppContext.Provider>
  ), 'flex-direction:column;gap:12px;padding:24px')
}

/** The computer answers on `version`, or (null) drops the link while it restarts, keeping the version it last said. */
export function setHost(version: string | null) {
  const driven = mirror as unknown as Driven
  if (version) driven.hostVersion = { version }
  driven.connection = { kind: version ? 'online' : 'connecting' }
  driven.changed()
}

export function unmount() {
  (mirror as unknown as Driven | null)?.cloudUpdateWait.stop()
  mirror = null
}
