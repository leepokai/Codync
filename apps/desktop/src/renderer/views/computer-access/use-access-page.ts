import { useEffect, useRef } from 'react'
import type { AccessPage, ComputerAccessStep } from '../../../shared/computer-access'
import type { ScreenState } from '../../../shared/models'
import { resumedPage } from '../../lib/access-onboarding'
import { prefs, usePref } from '../../lib/prefs'
import { analytics } from '../../store/analytics'

/** The setup page shown, kept in a pref so setup picks up there when macOS quits and reopens the app for a permission.
 * A saved page is picked up once the computer's state is known; moving on by hand ends that. `clear`: setup is left. */
export function useAccessPage(pages: AccessPage[], step: ComputerAccessStep, screen: ScreenState | null) {
  const [saved, setSaved] = usePref(prefs.accessOnboardingPage)
  const selection = pages.find((page) => page === saved) ?? pages[0]!
  const resuming = useRef(saved !== null)
  const choose = (page: AccessPage | null) => {
    resuming.current = false
    setSaved(page)
  }
  useEffect(() => {
    if (!resuming.current) return
    const page = resumedPage(pages, selection, step, screen)
    if (!page) return
    resuming.current = false
    analytics.track({ event: 'computer_access_resumed', page, advanced: page !== selection })
    setSaved(page)
  }, [selection, step, screen])
  return { selection, setSelection: choose, clear: () => choose(null) }
}
