// Loaded into the running window by e2e/cloud-update-stall.spec.ts (through the dev server): a real BotMirror for a
// Codync Cloud computer behind this app, whose update never lands (#802), a state a sandbox never reaches. The wait is
// cut from 10 minutes to `waitMs`; everything else (the mirror's states, the card, the status line) is the app's own.
import type { Computer } from '../src/shared/models'
import type { CloudUpdateWait } from '../src/renderer/lib/host-update'
import type { AppModel } from '../src/renderer/store/app-model'
import { BotMirror } from '../src/renderer/store/bot-mirror'
import type { BotStore } from '../src/renderer/store/bot-store'
import { AppContext, StoreContext } from '../src/renderer/store/context'
import { Observable, useModel } from '../src/renderer/lib/observable'
import { UpdateNeededCard } from '../src/renderer/views/UpdateNeededCard'
import { mountOverlay } from './overlay'

/** The fields of the mirror this fixture moves by hand, as the transport would, and the wait it cuts short. */
interface Driven {
  hostVersion: { version: string }
  connection: { kind: string }
  cloudUpdateWait: CloudUpdateWait
  changed(): void
}

function Status({ mirror }: { mirror: BotMirror }) {
  useModel(mirror)
  return <div className="e2e-cloud-status">{mirror.connectionLabel}</div>
}

let driven: Driven

export function mount(waitMs: number) {
  const mirror = new BotMirror({ id: 'e2e-cloud-stall', name: 'Cloud' } as unknown as Computer, false,
    () => { throw new Error('no transport in this fixture') }, '9.0.0', 'e2e-cloud-stall')
  driven = mirror as unknown as Driven
  driven.cloudUpdateWait.wait = waitMs
  mirror.setCloudHosting({ provider: 'e2e', providerName: 'E2E', region: 'here', state: 'running' })
  setHost('2.0.0')
  const unmount = mountOverlay('e2e-cloud-stall', (
    // The card reads nothing of the app for a computer the cloud updates.
    <AppContext.Provider value={new Observable() as unknown as AppModel}>
      <StoreContext.Provider value={mirror as unknown as BotStore}>
        <UpdateNeededCard />
        <Status mirror={mirror} />
      </StoreContext.Provider>
    </AppContext.Provider>
  ), 'flex-direction:column;gap:12px;padding:24px')
  return () => { unmount(); driven.cloudUpdateWait.stop() }
}

/** The computer answers on `version`, or (null) drops the link while it restarts, keeping the version it last said. */
export function setHost(version: string | null) {
  if (version) driven.hostVersion = { version }
  driven.connection = { kind: version ? 'online' : 'connecting' }
  driven.changed()
}
