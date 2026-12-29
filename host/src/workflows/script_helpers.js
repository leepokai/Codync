// Claude scripts use unescape(encodeURIComponent(text)) for the UTF-8 byte string.
// Keep the parser in standard mode instead of enabling all Annex B extensions.
function unescape(value) {
  return String(value).replace(/%(?:u([0-9a-fA-F]{4})|([0-9a-fA-F]{2}))/g,
    (_, unit, byte) => String.fromCharCode(parseInt(unit ?? byte, 16)))
}

const budget = Object.freeze({
  total: TOKEN_LIMIT,
  spent: __spent,
  remaining() { return budget.total === null ? Infinity : Math.max(0, budget.total - budget.spent()) }
})

// These functions run in the isolated child. The host supplies the numeric limits.
// Errors travel to the clients as exact translation keys.
function parallel(steps) {
  if (!Array.isArray(steps)) throw "This parallel didn't get a list of steps"
  if (steps.length > MAX_PARALLEL) throw "Too many steps at once"
  return Promise.all(steps.map(async step => {
    try { return await step() }
    catch (error) {
      log(String(error))
      return null
    }
  }))
}

async function pipeline(items, ...stages) {
  if (!Array.isArray(items)) throw "The pipeline didn't get a list"
  if (items.length > MAX_PARALLEL) throw "Too many steps at once"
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
  if (typeof callback !== "function") throw "Expected a timer callback"
  const [id, ready] = __timer(delay)
  ready.then(() => callback(...args)).catch(__timerFailed)
  return id
}
