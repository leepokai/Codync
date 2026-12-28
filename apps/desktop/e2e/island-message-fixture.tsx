// Loaded into the running window by e2e/island-ime.spec.ts (through the dev server): the notch's message field
// over the window, since a sandbox run keeps the island window off the screen.
import { useModel } from '../src/renderer/lib/observable'
import { IslandModel } from '../src/renderer/views/island/island-model'
import { Message } from '../src/renderer/views/island/IslandViews'
import { mountOverlay } from './overlay'

/** Mounts the field; `resets` counts its composition-reset failure events instead of sending them. */
export function mount(resets: { count: number }) {
  const model = new IslandModel()
  model.compositionReset = () => void resets.count++
  model.summary = {
    bots: [{ ref: 'e2e', name: 'Writer', shape: 'blob', color: 'blue', status: 'idle', chat: 'idle', backend: 'Claude Code', folder: 'e2e', detail: '', startedAt: null, reply: null, steps: [], error: null }],
    permissions: [],
    usage: [],
  }
  model.messageRef = 'e2e'
  return mountOverlay('e2e-island-message island-root', <Island model={model} />)
}

/** Follows the model as IslandWindow does. */
function Island({ model }: { model: IslandModel }) {
  useModel(model)
  return <Message model={model} />
}
