// pngjs, the one package these tools use, installed here on first use: nobody has to run npm in this folder first.
import { execFileSync } from 'node:child_process'
import { existsSync } from 'node:fs'
import { join } from 'node:path'

if (!existsSync(join(import.meta.dirname, 'node_modules/pngjs'))) {
  execFileSync('npm', ['ci', '--ignore-scripts', '--no-audit', '--no-fund', '--loglevel=error'], { cwd: import.meta.dirname, stdio: ['ignore', 'ignore', 'inherit'] })
}
export const { PNG } = await import('pngjs')
