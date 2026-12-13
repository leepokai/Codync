// The one place the e2e scripts wait on a condition: it asks `check` again every `every` ms until it returns something
// truthy, and throws when `timeout` ms pass first. The wait ends the moment the condition holds; a bare sleep never
// does (tools/repo-lint.mjs, `fixed-sleep`).

/** Resolves to `check`'s first truthy result; rejects with `what` after `timeout` ms. */
export async function until(check, { timeout, every = 200, what = 'the condition' }) {
  const end = Date.now() + timeout
  for (;;) {
    const found = await check()
    if (found) return found
    if (Date.now() >= end) throw new Error(`${what} didn't hold within ${Math.round(timeout / 1000)} s.`)
    // sleep-ok: the poll interval of this loop, which ends the moment `check` holds.
    await new Promise((resolve) => setTimeout(resolve, every))
  }
}
