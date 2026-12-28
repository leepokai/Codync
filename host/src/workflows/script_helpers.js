// These functions run in the isolated child. The host supplies the numeric limits.
function parallel(steps) {
  if (!Array.isArray(steps)) throw new TypeError("This parallel didn't get a list of steps")
  if (steps.length > MAX_PARALLEL) throw new RangeError("Too many steps at once")
  return Promise.all(steps.map(step => step()))
}

async function pipeline(items, ...stages) {
  if (!Array.isArray(items)) throw new TypeError("The pipeline didn't get a list")
  if (items.length > MAX_PARALLEL) throw new RangeError("Too many steps at once")
  if (!stages.length || stages.length > MAX_STAGES) throw new RangeError("Too many stages")
  let current = items
  for (const stage of stages) {
    current = await Promise.all(current.map((value, index) => stage(value, items[index], index)))
  }
  return current
}
