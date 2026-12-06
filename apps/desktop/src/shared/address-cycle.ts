/**
 * The addresses of one channel, in the order its reconnects try them: each call gives the next, wrapping around, so a
 * dial after a failure is a different address (`RelayChannel.again()` -> `open()` -> `dial()`). One address keeps
 * returning itself, which is what a pairing channel wants.
 */
export function rotating(addresses: string[]): () => string {
  let next = 0
  return () => {
    const address = addresses[next % Math.max(addresses.length, 1)] ?? ''
    next += 1
    return address
  }
}
