import { errorText } from '../../lib/error-text.ts'

/** Turns hop-limit review on or off. A refusal is shown; the switch puts the old value back itself. */
export async function changeHopReview(
  store: {
    setHopReview(on: boolean): Promise<void>
    setError(message: string | null): void
  },
  on: boolean,
): Promise<void> {
  try {
    await store.setHopReview(on)
  } catch (e) {
    store.setError(errorText(e))
  }
}
