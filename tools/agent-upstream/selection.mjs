// What a run of check.mjs selects: the scenarios each agent of accepted.json runs. A manual run's --only or --scenario
// that selects nothing is an error, never a green run that tested no agent (a typo in a workflow_dispatch input).

/** The scenarios of `all` that `backend` runs, of `picked` when given. A `real` agent (no mock: real model turns on a
 * paid account) runs only the scenarios marked `real`, and any other agent never runs those. */
export const scenariosOf = (all, backend, picked, real = false) =>
  all.filter((s) => (!s.agents || s.agents.includes(backend)) && Boolean(s.real) === real && (!picked || picked.includes(s.name)));

/** Throws when `only` names no backend of `accepted`, a `picked` name no scenario, or the selection runs no scenario at all. */
export function checkSelection(accepted, all, only, picked) {
  for (const name of picked ?? []) if (!all.some((s) => s.name === name)) throw new Error(`no scenario ${name}: ${all.map((s) => s.name).join(", ")}`);
  const backends = [...new Set(Object.values(accepted).map((a) => a.backend))];
  if (only && !backends.includes(only)) throw new Error(`no backend ${only} in accepted.json: ${backends.join(", ")}`);
  const real = new Set(Object.values(accepted).filter((a) => a.real).map((a) => a.backend));
  const selected = backends.filter((b) => (only ? b === only : !real.has(b)));
  if (!selected.some((b) => scenariosOf(all, b, picked, real.has(b)).length)) throw new Error(`no scenario of ${picked.join(", ")} runs on ${selected.join(", ")}`);
}

// Kilo keeps a process for each warm bot. Run the many bots of mode-switch between clean host
// boundaries, without splitting the turns of a scenario or changing which cases the check runs.
export function restartBetween(backend, previous, next) {
  return backend === "kilo" && [previous, next].includes("mode-switch");
}
