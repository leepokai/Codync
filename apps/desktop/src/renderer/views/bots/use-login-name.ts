import type { Login } from '@shared/fallbacks'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { loginName } from './seats'

/** What a line calls a login on this computer (`loginName`): "Claude Code (Work)". */
export function useLoginName(): (login: Login, own: boolean) => string {
  const tr = useTr()
  const store = useStore()
  return (login, own) => loginName(store.hello?.backends ?? [], login, own, (id) => store.backendName(id), tr)
}
