// These functions run in the isolated child. The host supplies the numeric limits.
function parallel(steps) {
  if (!Array.isArray(steps)) throw new TypeError("This parallel didn't get a list of steps")
  if (steps.length > MAX_PARALLEL) throw new RangeError("Too many steps at once")
  return Promise.all(steps.map(async step => {
    try { return await step() }
    catch (error) {
      log(String(error))
      return null
    }
  }))
}

async function pipeline(items, ...stages) {
  if (!Array.isArray(items)) throw new TypeError("The pipeline didn't get a list")
  if (items.length > MAX_PARALLEL) throw new RangeError("Too many steps at once")
  if (!stages.length) throw new RangeError("The pipeline didn't get a stage")
  // One chain per item. The returned array alone waits for every chain.
  return Promise.all(items.map(async (item, index) => {
    let value = item
    for (const stage of stages) value = await stage(value, item, index)
    return value
  }))
}

const console = Object.freeze({
  log: (...values) => log(values.join(" ")),
  warn: (...values) => log(values.join(" ")),
  error: (...values) => log(values.join(" "))
})

function setTimeout(callback, delay, ...args) {
  if (typeof callback !== "function") throw new TypeError("Expected a timer callback")
  const [id, ready] = __timer(delay)
  ready.then(() => callback(...args))
  return id
}
