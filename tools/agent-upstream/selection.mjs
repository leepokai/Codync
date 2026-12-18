// What a run of check.mjs selects: the scenarios each agent of accepted.json runs. A manual run's --only or --scenario
// that selects nothing is an error, never a green run that tested no agent (a typo in a workflow_dispatch input).

/** The scenarios of `all` that `backend` runs, of `picked` when given. */
export const scenariosOf = (all, backend, picked) => all.filter((s) => (!s.agents || s.agents.includes(backend)) && (!picked || picked.includes(s.name)));

/** Throws when `only` names no backend of `accepted`, a `picked` name no scenario, or the selection runs no scenario at all. */
export function checkSelection(accepted, all, only, picked) {
  for (const name of picked ?? []) if (!all.some((s) => s.name === name)) throw new Error(`no scenario ${name}: ${all.map((s) => s.name).join(", ")}`);
  const backends = [...new Set(Object.values(accepted).map((a) => a.backend))];
  if (only && !backends.includes(only)) throw new Error(`no backend ${only} in accepted.json: ${backends.join(", ")}`);
  const selected = backends.filter((b) => !only || b === only);
  if (!selected.some((b) => scenariosOf(all, b, picked).length)) throw new Error(`no scenario of ${picked.join(", ")} runs on ${selected.join(", ")}`);
}
