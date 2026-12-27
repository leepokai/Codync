// Loaded first in every desktop unit test process (`node --import`, apps/desktop's `npm test`): fails it at once when
// its home is not the empty one tools/temp-home.mjs made, so no test reads the real ~/.codync, logins or keys.
import { homedir } from 'node:os'

const temp = process.env.CODYNC_TEST_HOME
if (!temp || homedir() !== temp) {
  console.error(`Tests must not run in the real home folder (${homedir()}). Run them through npm test, which uses tools/temp-home.mjs (docs/guides/test-stack/host-tests.md#tests-never-see-the-real-home).`)
  process.exit(1)
}
