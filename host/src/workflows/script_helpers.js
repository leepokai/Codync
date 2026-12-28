// These functions run in the isolated child. The host supplies the numeric limits.
// Errors travel to the clients as exact translation keys.
function parallel(steps) {
  if (!Array.isArray(steps)) throw "This parallel didn't get a list of steps"
  if (steps.length > MAX_PARALLEL) throw "Too many steps at once"
  return Promise.all(steps.map(step => step()))
}

async function pipeline(items, ...stages) {
  if (!Array.isArray(items)) throw "The pipeline didn't get a list"
  if (items.length > MAX_PARALLEL) throw "Too many steps at once"
  if (!stages.length || stages.length > MAX_STAGES) throw "Too many stages"
  let current = items
  for (const stage of stages) {
    current = await Promise.all(current.map((value, index) => stage(value, items[index], index)))
  }
  return current
}
