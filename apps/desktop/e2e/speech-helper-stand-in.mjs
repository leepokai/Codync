#!/usr/bin/env node
// Stands in for the Mac's speech helper (native/speech-macos) in on-device-speech.spec.ts, which puts it in the sandbox's
// folder, where the app looks first (src/main/speech.ts). Someone says one sentence as soon as it listens, so no
// microphone, permission or Apple recognizer is needed. The language it's started in sets the scene:
//   de-DE   its speech model is on the way, and stays at 42% until that's stopped
//   ja-JP   its speech model arrives after three seconds
//   fr-FR   its speech model isn't here, and there's no internet to get it
//   others  ready at once

const option = (name) => {
  const at = process.argv.indexOf(name)
  return at < 0 ? undefined : process.argv[at + 1]
}
const write = (event) => process.stdout.write(`${JSON.stringify(event)}\n`)
/** Lasts as long as what it stands in for: a download, or a few words. */
const lasting = (ms) => new Promise((done) => setTimeout(done, ms)) // sleep-ok: speech takes time

const setting = option('--languages')
if (setting !== undefined) {
  const ids = ['de-DE', 'en-US', 'fr-FR', 'ja-JP', 'ks-IN', 'mul-IN']
  write({ ids, picked: ids.find((id) => id === setting.replace('_', '-')) })
  process.exit(0)
}

const language = option('--locale') ?? 'en-US'
const engine = 'speech_transcriber'
/** Words heard, whose last ones a stop still brings. */
let heard = ''
process.on('SIGINT', () => process.exit(0))
process.on('SIGTERM', () => {
  if (heard) write({ type: 'said', text: 'Run the tests again.' })
  process.exit(0)
})
// The app is gone.
process.stdin.on('end', () => process.exit(0)).resume()

if (language === 'fr-FR') {
  write({ type: 'error', kind: 'offline' })
  process.exit(0)
}
if (language === 'de-DE' || language === 'ja-JP') {
  write({ type: 'preparing', engine, language })
  write({ type: 'preparing', engine, language, share: 0.42 })
  await (language === 'ja-JP' ? lasting(3000) : new Promise(() => {}))
}
write({ type: 'started', engine })
for (heard of ['Run', 'Run the tests']) {
  write({ type: 'level', value: 0.6 })
  await lasting(200)
  write({ type: 'heard', text: heard })
}
if (option('--pause')) {
  await lasting(300)
  write({ type: 'said', text: 'Run the tests again.' })
  heard = ''
}
write({ type: 'level', value: 0 })
