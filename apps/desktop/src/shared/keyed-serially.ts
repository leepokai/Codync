/** Runs one key's work in call order, failed or not; different keys run together. */
export function keyedSerially() {
  const pending = new Map<string, Promise<void>>()
  return <T>(key: string, work: () => Promise<T>): Promise<T> => {
    const next = (pending.get(key) ?? Promise.resolve()).then(work)
    const idle = next.then(() => {}, () => {})
    pending.set(key, idle)
    void idle.then(() => { if (pending.get(key) === idle) pending.delete(key) })
    return next
  }
}
