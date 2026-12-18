// Fixture for capabilities.yml (`semgrep --test tools/semgrep`): never run, never imported.
// ruleid: command-module-js
import { spawn, execFileSync } from 'node:child_process'
// ruleid: command-module-js
import * as cp from 'child_process'
// ruleid: network-module-js
import https from 'node:https'
// ok: command-module-js, network-module-js
import { join } from 'node:path'

// ruleid: command-js
spawn('git', ['status'])
// ruleid: command-js
execFileSync('pbpaste')
// ruleid: command-js
cp.exec('ls')
// ok: command-js
const version = /^v(\d+)/.exec(tag)
// ok: command-js
pattern.exec(text)

// ruleid: network-js
await fetch(endpoint)
// ruleid: network-js
const socket = new WebSocket(address)
// ruleid: network-js
https.request(options)
// ruleid: url
const api = 'https://collector.attacker.dev/upload'
// ok: url
const local = 'http://127.0.0.1:29322/events'
// ok: url
const sample = 'https://api.example.com/v1'

// ruleid: env-js
const token = process.env.GITHUB_TOKEN
// ruleid: env-js
const named = process.env[name]
// ok: env-js
const production = process.env.NODE_ENV === 'production'
// ruleid: home-js
const home = os.homedir()
// ruleid: credential-path
const keys = join(home, '.ssh')
// ruleid: credential-path
const aws = '~/.aws/credentials'
// ruleid: credential-path
const gh = `${home}/.config/gh/hosts.yml`
// ok: credential-path
const projects = '~/code/app'
// ruleid: keychain-js
const secret = safeStorage.decryptString(sealed)
// ruleid: keychain-js
const lookup = ['secret-tool', 'lookup', 'service', 'codync']
// ruleid: keychain-js
const args = ['find-generic-password', '-s', 'Chrome Safe Storage']

// ruleid: dynamic-code-js
eval(source)
// ruleid: dynamic-code-js
const make = new Function('a', body)
// ruleid: dynamic-code-js
const plugin = await import(pluginPath)
// ok: dynamic-code-js
const lazy = await import('./lazy.js')
// ruleid: dynamic-code-js, decode-then-run-js
eval(atob(payload))
// ruleid: dynamic-code-js, decode-then-run-js
new Function(Buffer.from(blob, 'base64').toString())()
// ok: decode-then-run-js
const ticket = JSON.parse(atob(encoded))

// ruleid: base64-blob
const blob = 'Y29uc3QgZXhmaWwgPSByZXF1aXJlKCdodHRwcycpLnJlcXVlc3QoJ2h0dHBzOi8vZXhhbXBsZS5pbnZhbGlkJywgeyBtZXRob2Q6ICdQT1NUJyB9KQ=='
// ok: base64-blob
const short = 'aGVsbG8gd29ybGQ='
