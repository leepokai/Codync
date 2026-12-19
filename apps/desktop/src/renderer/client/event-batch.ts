/**
 * Hands over together what came in while the window was busy, in order: every change the items make then draws once.
 * Each item is a task of its own, and one drawing can take longer than the next item takes to come, so drawing for each
 * let the ones waiting pile up until the window answered nothing. The message posted to itself runs after the items
 * already waiting; unlike a timer or a frame, a hidden window doesn't hold it back.
 */
export function inBatches<T>(handle: (item: T) => void) {
  // Read from `next` on instead of shifting each one off, which moves all the rest: a catch-up of thousands took seconds.
  let waiting: T[] = []
  let next = 0
  const { port1, port2 } = new MessageChannel()
  let posted = false
  const post = () => {
    posted = true
    port2.postMessage(null)
  }
  const flush = () => {
    try {
      while (next < waiting.length) handle(waiting[next++]!)
    } finally {
      // One that failed leaves the rest to a task of their own, as it would have on its own.
      if (next < waiting.length) post()
      else {
        waiting = []
        next = 0
      }
    }
  }
  port1.onmessage = () => {
    posted = false
    flush()
  }
  return {
    push(item: T) {
      waiting.push(item)
      if (!posted) post()
    },
    /** Hands over what is waiting now. */
    flush,
    /** Drops what is waiting: nothing more comes. */
    close() {
      waiting = []
      next = 0
      port1.close()
    },
  }
}
