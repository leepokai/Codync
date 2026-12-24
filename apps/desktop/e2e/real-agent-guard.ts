import type { FullResult, Reporter, TestCase } from '@playwright/test/reporter'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { sandbox } from './sandbox.ts'

// The sandbox host refuses every real agent's registry build and install script, and to give an agent CLI installed on
// this computer a message, and notes each refusal in this file (`CODYNC_REFUSE_REAL_AGENTS`, set by tools/dev.mjs
// --cdp; host/crates/agent/src/real_agents.rs), one `<agent>\t<what>`
// line each. This reporter fails the run, naming the spec that caused each one: a spec starts only the
// scripted agents, never a real agent (docs/guides/test-stack/real-agents.md#agents-on-this-computer).
const REFUSED_FILE = 'refused-real-agents.log'

type Refusal = { spec: string; lines: string[] }

export default class RealAgentGuard implements Reporter {
  private file = ''
  private seen = 0
  private refusals: Refusal[] = []

  onBegin() {
    this.file = join(sandbox().home, REFUSED_FILE)
    this.seen = this.read().length
  }

  onTestEnd(test: TestCase) {
    this.take(`${test.location.file.replace(/^.*[\\/]e2e[\\/]/, 'e2e/')}:${test.location.line} › ${test.title}`)
  }

  async onEnd(result: FullResult): Promise<{ status: FullResult['status'] } | undefined> {
    // A refusal the last spec's background work made after it ended.
    this.take('after the last spec')
    if (!this.refusals.length) return undefined
    console.error('\nThe sandbox host refused a real agent (a spec must run a stand-in: docs/guides/test-stack/real-agents.md#agents-on-this-computer):')
    for (const { spec, lines } of this.refusals) console.error(`  ${spec}: ${lines.join(', ')}`)
    return { status: result.status === 'interrupted' ? 'interrupted' : 'failed' }
  }

  /** The refusals noted since the last look, put on `spec`. */
  private take(spec: string) {
    const all = this.read()
    const added = all.slice(this.seen)
    this.seen = all.length
    if (!added.length) return
    const lines = added.map((line) => line.replace('\t', ' '))
    this.refusals.push({ spec, lines })
    console.error(`\n${spec} made the sandbox host refuse a real agent: ${lines.join(', ')}`)
  }

  private read(): string[] {
    try {
      return readFileSync(this.file, 'utf8').split('\n').filter(Boolean)
    } catch {
      return []
    }
  }
}
