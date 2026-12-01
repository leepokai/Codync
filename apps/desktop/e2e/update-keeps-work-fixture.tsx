// Loaded into the running window by e2e/update-keeps-work.spec.ts (through the dev server): the Computers card's Codync row
// for computers behind the latest release, which a sandbox host (a development build, no release lookup) never is.
import type { Hello } from '../src/shared/models'
import { Observable } from '../src/renderer/lib/observable'
import { BotMirror } from '../src/renderer/store/bot-mirror'
import type { BotStore } from '../src/renderer/store/bot-store'
import { CodyncVersionRow } from '../src/renderer/views/settings/CodyncVersionRow'
import { mountOverlay } from './overlay'

/** The fields the row's real `hostVersionLine` reads, for a computer on 2.56.0 that found 2.57.0. */
class FakeStore extends Observable {
  hostName = 'Mini'
  hostUpdate = null
  cloudHosting = null
  hostUpdateWaitEnds = null
  mismatch = null
  hostVersionLine = BotMirror.prototype.hostVersionLine
  constructor(readonly hello: Partial<Hello>) { super() }
  requestHostUpdate() {}
}

/** Rows for a Mac that keeps its bots working, a Windows computer and an older host (no `keepsWork`). */
export function mount() {
  const hellos: Partial<Hello>[] = [
    { version: '2.56.0', latestVersion: '2.57.0', canUpdate: true, os: 'macos', keepsWork: true },
    { version: '2.56.0', latestVersion: '2.57.0', canUpdate: true, os: 'windows', keepsWork: false },
    { version: '2.55.0', latestVersion: '2.57.0', canUpdate: true, os: 'macos' },
  ]
  return mountOverlay('e2e-keeps-work', (
    <>{hellos.map((hello, i) => (
      <div key={i} className={`e2e-keeps-work-${i}`}><CodyncVersionRow store={new FakeStore(hello) as unknown as BotStore} /></div>
    ))}</>
  ), 'flex-direction:column;gap:12px;padding:24px')
}
