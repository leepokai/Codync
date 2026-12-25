// Keeps the phones' flows off the agents installed on this computer, and the accounts they are signed in to
// (docs/guides/test-stack/stand-ins.md#no-message-to-an-installed-agent). A `--cdp` sandbox's host refuses to start one
// and notes it in this file, one `<agent>\t<what>` line each (host/crates/agent/src/real_agents.rs). A flow can pass all
// the same, since many never look at the answer, so tools/maestro-run.mjs fails the run. The desktop's specs have the
// same in apps/desktop/e2e/real-agent-guard.ts.
import { existsSync, readFileSync } from 'node:fs'
import { join } from 'node:path'

const REFUSED_FILE = 'refused-real-agents.log'
const FIX = `Give the bot a scripted agent (backend: 'custom', or the agent's own name, with a fixture's \`command\`; \`command: 'unused'\` when nothing is sent), or a thread without a bot the stand-in \`backend: 'devin'\`: docs/guides/test-stack/stand-ins.md#no-message-to-an-installed-agent`

/** A tap on an agent's Install that the host refused: agent-install.yaml taps one, and it reaches no account. */
const isInstall = (line) => line.endsWith('\tinstall')

/**
 * Watches the refusals of the sandbox in the folder `home` from now on. Throws when its host refuses nothing: started
 * without --cdp, it would send a flow's messages to the real agents.
 */
export function watchRefusals(home) {
  const file = join(home, REFUSED_FILE)
  if (!existsSync(file)) {
    throw new Error("This sandbox's host would send a flow's messages to the agents installed here, on their real accounts: stop it and start it with `npm run dev -- --cdp` in apps/desktop.")
  }
  const read = () => readFileSync(file, 'utf8').split('\n').filter(Boolean)
  let seen = read().length
  let found = []
  /** Puts the refusals noted since the last look on `where`. */
  const look = (where) => {
    const all = read()
    const added = all.slice(seen).filter((line) => !isInstall(line)).map((line) => line.replace('\t', ' '))
    seen = all.length
    if (added.length) found.push(`  ${where}: ${added.join(', ')}`)
  }
  return {
    /** A line of Maestro's output: each flow's end is one. */
    heard(line) {
      const flow = line.match(/\[(?:Passed|Failed)\] (\S+)/)?.[1]
      if (flow) look(`${flow}.yaml`)
    },
    /** Looks a last time, for the `flows` just run: what to say of the refusals noted during their run, null for none. */
    ofRun(flows) {
      look(flows.join(', '))
      const lines = found
      found = []
      return lines.length ? `The host refused a real agent while these flows ran (or one beside them on the other phone):\n${lines.join('\n')}\n${FIX}` : null
    },
  }
}
