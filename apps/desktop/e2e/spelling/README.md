# The sandbox's spelling dictionary

`en-US-10-2.bdic` is the English dictionary Electron downloads on Linux (`https://redirector.gvt1.com/edgedl/chrome/dict/en-us-10-2.bdic`), built by Chromium from [SCOWL's en_US](http://wordlist.sourceforge.net), whose [license](https://chromium.googlesource.com/chromium/deps/hunspell_dictionaries/+/refs/heads/main/README_en_US.txt) lets it be copied with its copyright notice. `tools/dev.mjs` puts it in an e2e sandbox's app data, so the specs don't wait for a download. It never ships with the app.

Its name carries the version Electron asks for. When `text-menu.spec.ts` finds another file beside it, an Electron update wants a newer one: replace this file with it.
