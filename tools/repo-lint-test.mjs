// Self-check for the repository lint: node tools/repo-lint-test.mjs. Runs it on a scratch repository.
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { designValues, fixed, PHONES, phoneTokens } from './phone-design-values.mjs'
import { textFit } from './phone-text-fit.mjs'
import { CATALOG } from './phrases.mjs'
import { lint } from './repo-lint.mjs'

// A git hook runs this with GIT_DIR, GIT_INDEX_FILE and friends pointing at the real repository: without clearing
// them, the scratch repository's init, add and commit would land there (once it committed onto the branch and set
// core.bare in the shared config).
for (const name of Object.keys(process.env)) if (name.startsWith('GIT_')) delete process.env[name]

let failures = 0
const check = (ok, what) => {
  if (!ok) {
    failures++
    console.error('FAIL', what)
  }
}

const repo = mkdtempSync(join(tmpdir(), 'repo-lint-'))
const git = (...args) => execFileSync('git', args, { cwd: repo, encoding: 'utf8', stdio: 'pipe' })
const write = (path, text) => {
  mkdirSync(dirname(join(repo, path)), { recursive: true })
  writeFileSync(join(repo, path), text)
}
const link = (path, target) => {
  rmSync(join(repo, path), { force: true })
  mkdirSync(dirname(join(repo, path)), { recursive: true })
  symlinkSync(target, join(repo, path))
}
const names = (options) => lint(repo, options).map(([check]) => check.name).sort()

try {
  git('init', '-q')
  write('AGENTS.md', 'rule\n'.repeat(100))
  write('web/AGENTS.md', 'rule\n')
  write('host/src/a.rs', 'tracing::warn!(error = format!("{e:#}"), "x");\nconn.execute("UPDATE t SET error = ?2", p);\nlet r = a % e;\n')
  write('apps/android/app/A.kt', '// The loop only leaves by return.\n@Suppress("UNREACHABLE_CODE")\nval a = 1\n@Suppress("DEPRECATION") fun b() {} // Old API.\n')
  write('apps/project.yml', 'CURRENT_PROJECT_VERSION: 24\n')
  write('apps/maestro/base.yaml', '- tapOn: "OK"\n')
  const brands = {
    desktop: ['apps/desktop/src/renderer/components/agent-brands.ts', (gemini) => `  'claude-acp': { color: '#D97757' },\n  gemini: { color: '#9178C7', gradient: 'linear-gradient(to ${gemini}, #4796E3, #9178C7, #C96673)' },\n`],
    ios: ['apps/ios/Kit/Sources/CodyncKit/Design/AgentBrand.swift', () => '"claude-acp": AgentBrand(color: 0xD97757),\n"gemini": AgentBrand(color: 0x9178C7, gradient: [0x4796E3, 0x9178C7, 0xC96673]),\n'],
    android: ['apps/android/app/src/main/kotlin/com/codync/android/AgentIcon.kt', () => '"claude-acp" to AgentBrand(0xFFD97757),\n"gemini" to AgentBrand(0xFF9178C7, listOf(0xFF4796E3, 0xFF9178C7, 0xFFC96673)),\n'],
  }
  for (const [path, text] of Object.values(brands)) write(path, text('top right'))
  const scale = {
    page: ['docs/design/visual-language.md', '---\ndescription: Read before you pick a color.\n---\n## Color\n\n| 3 | Not a step |\n\n## Spacing\n\n| Step | Its job |\n|---|---|\n| 2 | A note |\n| 8 | A row |\n\n## Shape\n\n| `radius-s` | 10 | Rows |\n| `radius-pill` | half its height | Chips |\n'],
    theme: ['apps/desktop/src/renderer/styles/theme.css', ':root {\n  --space-2: 2px;\n  --space-8: 8px;\n  --radius-s: 10px;\n  --radius-pill: 999px;\n}\n'],
    type: ['apps/desktop/src/renderer/lib/design-values.ts', 'export type Space = 0 | 2 | 8\n'],
    swift: [PHONES.swift.tokens, 'public enum Space {\n    public static let s2: CGFloat = 2\n    public static let s8: CGFloat = 8\n}\npublic enum Radius {\n    public static let s: CGFloat = 10\n    public static let bubble: CGFloat = 18\n    public static func tile(_ size: CGFloat) -> CGFloat { size * 0.28 }\n}\n'],
    kotlin: [PHONES.kotlin.tokens, 'object Space {\n    val s2 = 2.dp\n    val s8 = 8.dp\n}\nobject Radius {\n    val s = 10.dp\n    val bubble = 18.dp\n}\n'],
  }
  for (const [path, text] of Object.values(scale)) write(path, text)
  write('host/src/prompt/tag.rs', '    Handoff => "handoff",\n    CodyncNote => "codync_note",\n')
  write('host/src/tui/a.rs', 'let day = at.format("%Y-%m-%d");\n')
  write('host/src/prompt/element.rs', 'format!("<{name}>[Codync: x]")\n')
  // Rust slices and paths, other markup and comments aren't prompt text.
  write('host/src/f.rs', 'fn f(t: &[Task], r: Option<handoff::Reason>) {}\nlet s = "<div><handoffs>";\n/// A `<handoff>` and a [Codync: note].\n')
  git('add', '-A')
  git('-c', 'user.email=t@t', '-c', 'user.name=t', 'commit', '-qm', 'base')
  check(names().length === 0, `a clean tree passes: ${names()}`)

  // Trojan source: a bidi override, a zero-width space or a tag character, in any text file; an emoji's joiner passes.
  for (const hidden of ['\u202e', '\u200b', '\u{e0041}']) {
    write('web/x.ts', `const s = "a${hidden}b";\n`)
    check(names().join() === 'hidden-unicode', `flags U+${hidden.codePointAt(0).toString(16)}: ${names()}`)
  }
  check(lint(repo)[0]?.[1][0] === 'web/x.ts:1:const s = "a\\u{e0041}b";', `writes the character out: ${lint(repo)[0]?.[1]}`)
  // A staged file whose name git would quote (a space, non-ASCII) is still checked.
  write('web/w\u00e9 b.ts', 'const s = "a\u202eb";\n')
  git('add', 'web/w\u00e9 b.ts')
  check(names({ staged: true }).join() === 'hidden-unicode', `flags a quoted name staged: ${names({ staged: true })}`)
  git('rm', '-q', '--cached', 'web/w\u00e9 b.ts')
  rmSync(join(repo, 'web/w\u00e9 b.ts'))
  write('web/x.ts', 'const family = "\u{1f468}\u200d\u{1f469}";\n')
  check(names().length === 0, `a joiner passes: ${names()}`)
  rmSync(join(repo, 'web/x.ts'))
  // Secret files: env files, keys and token files; an env template passes.
  for (const file of ['.env', 'cloud/.env.production', 'apps/ios/AuthKey_X.p8', 'relay/.dev.vars', 'k/id_ed25519', 'x/token']) {
    write(file, 'x\n')
    git('add', file)
    check(names().join() === 'secret-files', `flags ${file}: ${names()}`)
    check(names({ staged: true }).join() === 'secret-files', `flags ${file} staged: ${names({ staged: true })}`)
    git('rm', '-q', '--cached', file)
    rmSync(join(repo, file))
  }
  write('.env.production.example', 'KEY=\n')
  git('add', '.env.production.example')
  check(names({ staged: true }).length === 0, `an env template passes: ${names({ staged: true })}`)
  git('rm', '-q', '--cached', '.env.production.example')
  rmSync(join(repo, '.env.production.example'))

  // The analytics catalogue and the code that sends events stay in step, and `track` accepts every desktop event.
  const catalogue = (rows) => `| Event | Sent by | When | Properties |\n|---|---|---|---|\n${rows.map((e) => `| \`${e}\` | x | y | z |\n`).join('')}\n## Screens\n\n| Screen | Where |\n|---|---|\n| \`chat\` | x |\n\n## Website\n\n\`download_clicked\` (\`platform\`)\n`
  const senders = {
    'host/src/analytics/event.rs': '            Self::HostStarted => "host_started",\n',
    'host/src/analytics/reported.rs': 'pub enum Reported {\n    AppOpened {\n        at_login: Option<bool>,\n    },\n    PlanViewed {\n        version: u32,\n    },\n}\n',
    'apps/desktop/src/shared/analytics.ts': "  | { event: 'app_opened' }\n  | { event: 'plan_viewed'; version: number }\n",
    'apps/desktop/src/main/analytics.ts': "  send('host_setup_failed', analyticsId(), {})\n",
    'apps/ios/Kit/Sources/CodyncKit/Analytics/AnalyticsEvent.swift': '        case .planViewed: "plan_viewed"\n        case .linkOpened(let link): "link_opened"\n',
    'apps/android/app/src/main/kotlin/com/codync/android/AnalyticsEvent.kt': '    data class PlanViewed(val version: Int) : AnalyticsEvent("plan_viewed") {\n',
    'cloud/src/analytics.ts': '  | { event: "cloud_computer_woken"; outcome: WokenOutcome }\n',
    'web/app/analytics.tsx': 'export function track(event: "download_clicked", props: { platform: Platform }): void;\n',
  }
  const catalogued = ['host_started', 'app_opened', 'plan_viewed', 'host_setup_failed', 'link_opened', 'cloud_computer_woken']
  for (const [path, text] of Object.entries(senders)) write(path, text)
  write('docs/reference/analytics-events.md', catalogue(catalogued))
  const analytics = () => lint(repo).find(([check]) => check.name === 'analytics-catalogue')?.[1] ?? []
  check(analytics().length === 0, `a catalogue in step passes: ${analytics()}`)
  write('docs/reference/analytics-events.md', catalogue(catalogued.filter((e) => e !== 'link_opened')))
  check(analytics().join() === 'docs/reference/analytics-events.md: no row for `link_opened`, which apps/ios/Kit/Sources/CodyncKit/Analytics/AnalyticsEvent.swift sends', `flags an event without a row: ${analytics()}`)
  write('docs/reference/analytics-events.md', catalogue([...catalogued, 'gone_event']))
  check(analytics().join() === 'docs/reference/analytics-events.md: `gone_event` has a row, but nothing sends it', `flags a row nothing sends: ${analytics()}`)
  write('docs/reference/analytics-events.md', catalogue([...catalogued, 'plan_tab_opened']))
  write('apps/desktop/src/shared/analytics.ts', `${senders['apps/desktop/src/shared/analytics.ts']}  | { event: 'plan_tab_opened'; outcome: 'shown' | 'no_tab' }\n`)
  check(analytics().join() === "apps/desktop/src/shared/analytics.ts: `plan_tab_opened` isn't an `analytics::Reported` variant, so the host's `track` refuses it", `flags a desktop event track refuses: ${analytics()}`)
  write('cloud/src/analytics.ts', 'export type CloudEvent = never\n')
  check(analytics().includes('cloud/src/analytics.ts: no event names read; update its pattern in ANALYTICS_SENDERS'), `flags a sender whose names stop matching: ${analytics()}`)
  for (const path of ['docs/reference/analytics-events.md', ...Object.keys(senders)]) rmSync(join(repo, path))
  check(names().length === 0, `no catalogue, no check: ${names()}`)

  // A crate apps/screen-linux builds on inherits nothing from the host's workspace.
  for (const inherited of ['[lints]\nworkspace = true\n', 'serde = { workspace = true }\n']) {
    write('host/crates/computer/Cargo.toml', inherited)
    check(names().join() === 'screen-linux-crates-stand-alone', `flags ${inherited}: ${names()}`)
  }
  rmSync(join(repo, 'host/crates/computer/Cargo.toml'))

  // Prompt text outside host/src/prompt: an old bracket header, a quote mark, a Codync tag by hand.
  for (const text of ['let s = "[Codync: hi]";', 'let s = format!("[Task] {t}");', 'let s = "«x»";', 'let s = "</handoff>";', 'if "<codync_note kind" in t:']) {
    write('host/tests/fixtures/g.py', `${text}\n`)
    check(names().join() === 'prompt-format', `flags ${text}: ${names()}`)
  }
  rmSync(join(repo, 'host/tests/fixtures/g.py'))
  write('host/src/b.rs', 'tracing::warn!(error = %e, "x");\ntracing::warn!(error = ?err, "y");\n')
  for (const shorthand of ['tracing::warn!(%error, "x");', 'tracing::debug!(?e, bot = %id, "x");', 'tracing::warn!(err = %e, "x");']) {
    write('host/src/c.rs', `${shorthand}\n`)
    check(names().includes('tracing-error-format'), `flags ${shorthand}`)
  }
  rmSync(join(repo, 'host/src/c.rs'))
  // A prompt goes to Claude Code in a file: `claude.cmd` takes no line break in an argument.
  for (const [flag, flagged] of [['--append-system-prompt', true], ['--system-prompt', true], ['--append-system-prompt-file', false], ['--system-prompt-file', false]]) {
    write('host/src/c.rs', `args.push("${flag}".to_owned());\n`)
    check(names().includes('prompt-as-argument') === flagged, `${flag}: ${names()}`)
  }
  rmSync(join(repo, 'host/src/c.rs'))
  // The brand tables agree on the gradient's direction, written each platform's way.
  write(brands.desktop[0], brands.desktop[1]('bottom'))
  check(names().join() === 'agent-brands,tracing-error-format', `flags a brand that differs: ${names()}`)
  write(brands.desktop[0], brands.desktop[1]('top right'))
  // An agent started past the bot's fallback chain; restarting a bot's own isn't one.
  write('host/src/d.rs', 'self.restart_agent().await;\n')
  check(!names().includes('agent-outside-fallback'), 'leaves restart_agent alone')
  for (const start of ['let conn = start_agent(backend, server).await?;', 'let (acp, rx) = Acp::spawn(&command, &cwd, &[])?;']) {
    write('host/src/d.rs', `${start}\n`)
    check(names().includes('agent-outside-fallback'), `flags ${start}`)
  }
  rmSync(join(repo, 'host/src/d.rs'))
  // This computer's own key goes out by one function in the host; another service's says so.
  for (const [path, line] of [
    ['host/src/d.rs', 'let call = http().post(url).bearer_auth(token.trim());'],
    ['host/src/d.rs', 'let call = http().post(url).header("authorization", format!("Bearer {token}"));'],
    ['host/src/d.rs', 'let token = std::fs::read_to_string(service::data_dir().join("token"))?;'],
  ]) {
    write(path, `${line}\n`)
    check(names().includes('local-key'), `flags ${line}`)
    write(path, `// local-key-ok: the provider's own.\n${line}\n`)
    check(!names().includes('local-key'), `lets a line with its reason pass: ${line}`)
    rmSync(join(repo, path))
  }
  for (const own of ['host/src/local_api/key.rs', 'host/src/market/update_tests.rs']) {
    write(own, 'let call = call.bearer_auth(&self.text);\n')
    check(!names().includes('local-key'), `leaves ${own} alone`)
    rmSync(join(repo, own))
  }
  // The page's spacing steps and corner radii are every client's tokens.
  for (const [[path, text], from, to] of [[scale.page, '| 8 |', '| 9 |'], [scale.theme, '--space-8: 8px', '--space-8: 9px'], [scale.type, '| 8', '| 8 | 12'], [scale.theme, '--radius-s: 10px', '--radius-s: 9px'],
    [scale.swift, 's8: CGFloat = 8', 's8: CGFloat = 9'], [scale.swift, ' s: CGFloat = 10', ' s: CGFloat = 9'], [scale.kotlin, 's8 = 8.dp', 's9 = 9.dp'], [scale.kotlin, 's = 10.dp', 's = 9.dp']]) {
    write(path, text.replace(from, to))
    check(names().join() === 'design-scale,tracing-error-format', `flags ${to} in ${path}: ${names()}`)
    write(path, text)
  }
  // On the phones a spacing, a corner, a text's size and a color is a token; the message names it.
  const phones = {
    swift: {
      view: 'apps/ios/Kit/Sources/CodyncUI/Row.swift',
      wrong: [
        ['Text("Hi").font(.system(size: compact ? 14 : 18))', 'use the text style .footnote'],
        ['.padding(.horizontal, 7)', 'use Space.s2 (2) or Space.s8 (8)'],
        ['HStack(alignment: .top, spacing: 8) {', '8 is Space.s8: write the token'],
        ['.padding(.top, isOpen ? Space.s8 : 9)', 'use Space.s8 (8)'],
        ['.background(tint, in: RoundedRectangle(cornerRadius: 11, style: .continuous))', 'use Radius.s (10) or Radius.bubble (18)'],
        ['Text(name).font(.system(size: 13, weight: .semibold))', 'use the text style .footnote'],
        ['.foregroundStyle(.white)', 'use a token of Palette'],
        ['.background(isPressed ? Color(hex: 0xEEEEEE) : .clear)', 'use a token of Palette'],
        ['.background(Palette.text.opacity(isPressed ? 0.14 : 0))', 'a fill is Palette.field'],
      ],
      right: ['.padding(.horizontal, Space.s8)', '.frame(width: 7, height: 0.5)', 'RoundedRectangle(cornerRadius: Radius.tile(40))', 'Image(systemName: "plus").font(.system(size: 13))',
        '.padding(.leading, CGFloat(depth + 1) * indent)', 'Palette.text.opacity(isShown ? 1 : 0)', '// .padding(7)', 'Text(".padding(7)")', '.offset(y: -3)'],
    },
    kotlin: {
      view: 'apps/android/app/src/main/kotlin/com/codync/android/Row.kt',
      wrong: [
        ['Modifier.padding(horizontal = 7.dp)', 'use Space.s2 (2) or Space.s8 (8)'],
        ['Arrangement.spacedBy((-8).dp)', '8.dp is Space.s8: write the token'],
        ['Spacer(Modifier.width(9.dp))', 'use Space.s8 (8)'],
        ['.clip(RoundedRectangle(11.dp))', 'use Radius.s (10) or Radius.bubble (18)'],
        ['Text(name, style = Type.system(13f).semibold)', 'use the text style Type.footnote'],
        ['Text(name, fontSize = 12.sp)', 'use the text style Type.caption'],
        ['Text(name, color = Color.White)', 'use a token of Palette'],
        ['Color(if (dark) 0xFF232323 else 0xFFF4F4F4)', 'use a token of Palette'],
        ['.background(Color(0xFFEEEEEE))', 'use a token of Palette'],
        ['.background(Palette.text.copy(alpha = if (pressed) 0.14f else 0f))', 'a fill is Palette.field'],
      ],
      right: ['Modifier.padding(horizontal = Space.s8)', 'Modifier.width(7.dp).height(0.5.dp)', 'RoundedRectangle(Radius.tile(40.dp))', 'TextStyle(letterSpacing = 1.sp)', '.background(Color.Transparent)',
        '/* .padding(7.dp) */', 'Text(".padding(7.dp)")', 'Modifier.offset(y = (-3).dp)'],
    },
  }
  // And nothing there keeps a text from wrapping or ending in "…"; the message names what to write.
  const texts = {
    swift: {
      view: phones.swift.view,
      wrong: [
        ['Text(name).fixedSize()', 'put what stands after words in `WordsRow`'],
        ['Text(name).fixedSize(horizontal: true, vertical: false)', '`.layoutPriority(1)`'],
        ['Image(systemName: "link").frame(width: 18)', '`.fixedTextSize()` before the `.frame`'],
        ['Image(systemName: on ? "a" : "b").font(.body.weight(.medium)).foregroundStyle(ink).frame(width: 44, height: 44)', '`.fixedTextSize()` before the `.frame`'],
        ['Image(systemName: "link")\n  // its slot\n  .frame(width: 18)', '`.fixedTextSize()` before the `.frame`'],
      ],
      right: ['Text(name).lineLimit(1)', 'Text(note).fixedSize(horizontal: false, vertical: true)', '// Text(name).fixedSize()', 'Text(".fixedSize()")',
        'Image(systemName: "link").font(.body)', 'Image(systemName: "link").font(.body).fixedTextSize().frame(width: 18)', 'Image(systemName: "link").font(.system(size: 9)).frame(width: 18)',
        'Image(systemName: "link").resizable().frame(width: 18)', 'Image(systemName: "link").frame(minWidth: 18)', 'Image(systemName: "link")\nText(name).frame(width: 18)'],
    },
    kotlin: {
      view: phones.kotlin.view,
      wrong: [
        ['import androidx.compose.material3.Text', 'import `com.codync.android.design.Text`'],
        ['import androidx.compose.material3.*', 'import `com.codync.android.design.Text`'],
        ['import androidx.compose.foundation.text.BasicText', 'import `com.codync.android.design.Text`'],
        ['androidx.compose.material3.Text(name)', 'import `com.codync.android.design.Text`'],
        ['Text(name, maxLines = 1, overflow = TextOverflow.Clip)', 'leave `overflow` out'],
        ['Text(name, softWrap = false)', '`maxLines = 1` ends it in "…"'],
        ['Text(name, Modifier.wrapContentWidth(Alignment.Start, unbounded = true))', 'let the text wrap'],
      ],
      right: ['import com.codync.android.design.Text', 'import androidx.compose.material3.TextField', 'Text(name, maxLines = 1)', '// softWrap = false', 'Text("softWrap = false")',
        'Modifier.wrapContentHeight(Alignment.Top, unbounded = true)'],
    },
  }
  const tokensOf = (language) => Object.fromEntries(['Space', 'Radius'].map((group) => [group.toLowerCase(), phoneTokens(scale[language][1], PHONES[language], group)]))
  const rules = [['design-values', phones, (text, language) => designValues(text, language, tokensOf(language))], ['text-fit', texts, textFit]]
  for (const [rule, cases, read] of rules) {
    for (const [language, { view, wrong, right }] of Object.entries(cases)) {
      const said = (text) => read(`${text}\n`, language).map(({ line, message }) => `${line}: ${message}`)
      for (const [line, says] of wrong) {
        const found = said(`first\n${line}`)
        check(found.length === 1 && found[0].startsWith('2: ') && found[0].includes(says), `${line} says "${says}": ${found}`)
      }
      check(!said(right.join('\n')).length, `${rule} in ${language}: lets what is right, comments and words pass: ${said(right.join('\n'))}`)
      // An exception says why, on its line or the line above.
      const [[line]] = wrong
      const reason = `${rule.replace(/s$/, '')}-ok:`
      for (const [excuse, passes] of [[`${line} // ${reason} drawn`, true], [`// ${reason} drawn\n${line}`, true], [`${line} // ${reason}`, false]]) {
        check(!said(excuse).length === passes, `${excuse} ${passes ? 'passes' : 'fails'}: ${said(excuse)}`)
      }
      // The repository's lint runs it on the phone's sources.
      write(view, `first\n${line}\n`)
      const found = lint(repo).find(([{ name }]) => name === rule)?.[1] ?? []
      check(found.length === 1 && found[0].startsWith(`${view}:2: `), `${rule} runs on ${language}: ${found}`)
      rmSync(join(repo, view))
    }
  }
  // `--fix` writes a number that a token holds as that token, and imports it.
  const fix = (language, text, file) => fixed(text, language, designValues(text, language, tokensOf(language)), file)
  check(fix('swift', 'view.padding(.top, min(items.count, 2) > 1 ? 8 : 0)', phones.swift.view).includes('min(items.count, 2) > 1 ? Space.s8 : 0'), 'fixes lengths only in a conditional')
  check(fix('swift', 'import SwiftUI\nview.padding(8).padding(9)\n', phones.swift.view) === 'import CodyncKit\nimport SwiftUI\nview.padding(Space.s8).padding(9)\n', 'fixes and imports in Swift')
  check(fix('kotlin', 'package a\n\nimport androidx.compose.ui.unit.dp\nimport b.C\n\nval x = PaddingValues(8.dp, 2.dp)\n', phones.kotlin.view)
    === 'package a\n\nimport b.C\nimport com.codync.android.design.Space\n\nval x = PaddingValues(Space.s8, Space.s2)\n', 'fixes and imports in Kotlin')
  // The phones' views give their texts to the translator, checked in the tree and in a commit (interface-text-test.mjs has the rule's cases).
  const read = [CATALOG, phones.swift.view, phones.kotlin.view]
  for (const [texts, wrong] of [[['Text("New bot")', 'Text("New bot")'], 2], [['Text(L10n.tr("New bot"))', 'Text(tr("New bot"))'], 0]]) {
    const files = ['{ "New bot": "新 Bot" }', `let row = ${texts[0]}`, `fun row() = ${texts[1]}`]
    read.forEach((path, i) => write(path, `${files[i]}\n`))
    git('add', ...read)
    for (const staged of [false, true]) {
      const said = lint(repo, { staged }).find(([{ name }]) => name === 'interface-text')?.[1] ?? []
      check(said.length === wrong, `${wrong} untranslated${staged ? ' staged' : ''}: ${said}`)
    }
  }
  git('rm', '-q', '--cached', ...read)
  for (const path of read) rmSync(join(repo, path))
  write('apps/android/app/B.kt', 'val x = 1\n@SuppressLint("ViewConstructor")\nclass V\n')
  // Windows has no `/tmp`: code that takes it for a folder is flagged, unless Windows is set apart there.
  const usesTmp = (files) => {
    for (const [path, text] of Object.entries(files)) write(path, text)
    const found = lint(repo, { only: 'tmp-folder' })[0]?.[1] ?? []
    for (const path of Object.keys(files)) rmSync(join(repo, path))
    return found.map((hit) => hit.split(':').slice(0, 2).join(':')).join()
  }
  const rust = 'host/src/chat/t.rs'
  const inTest = (body, attribute, head = 'fn finds_it() {') => `#[cfg(test)]\nmod tests {\n    #[cfg(unix)]\n    fn before() {}\n\n${attribute ? `    ${attribute}\n` : ''}    #[test]\n    ${head}\n        ${body}\n    }\n}\n`
  for (const body of ['save(&bot("a", "Ada", "/tmp"));', 'json!({"cwd": "/tmp"});', 'r#"{"cwd":"/tmp"}"#;', '"{\\"cwd\\":\\"/tmp\\"}";', 'format!("/tmp/x-{id}");', 'std::fs::write("/tmp/x", "y");']) {
    check(usesTmp({ [rust]: inTest(body) }) === `${rust}:8`, `flags ${body}`)
  }
  for (const attribute of ['#[cfg(windows)]', '#[cfg(any(unix, test))]', '#[cfg(not(target_os = "linux"))]', '#[cfg(feature = "usage")]']) {
    check(usesTmp({ [rust]: inTest('spawn("/tmp");', attribute) }) === `${rust}:9`, `flags it under ${attribute}`)
  }
  for (const body of ['prepare("/tmp/slot");', 'save(&bot("a", "Ada", "/nowhere"));', 'cut("/private/tmp");', 'assert_eq!(writes("/tmp"), cfg!(unix));', 'if cfg!(unix) {\n            add("/tmp");\n        }']) {
    check(usesTmp({ [rust]: inTest(body) }) === '', `leaves ${body} alone`)
  }
  for (const attribute of ['#[cfg(unix)]', '#[cfg(not(windows))]', '#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]', '#[cfg(unix)]\n    /// Needs a shell.\n    #[expect(\n        dead_code,\n        reason = "x"\n    )]']) {
    for (const head of ['fn finds_it() {', 'fn finds_it(\n        id: &str,\n    ) -> Vec<Id> {']) {
      check(usesTmp({ [rust]: inTest('let ids = [\n            start("/tmp"),\n        ];', attribute, head) }) === '', `leaves code under ${attribute} alone: ${head}`)
    }
  }
  const spawns = 'fn f() {\n    spawn("/tmp");\n}\n'
  check(usesTmp({ 'host/tests/a.rs': `//! Stops.\n#![cfg(unix)]\n\n${spawns}` }) === '', 'leaves a file for Unix alone')
  check(usesTmp({ 'host/src/x/mod.rs': '#[cfg(target_os = "linux")]\npub(crate) mod jail;\nmod door;\n', 'host/src/x/jail.rs': spawns, 'host/src/x/jail/walls.rs': spawns, 'host/src/x/door.rs': spawns }) === 'host/src/x/door.rs:2', 'leaves the files of a module for Linux alone')
  // A sleep in e2e code fails unless a `sleep-ok:` reason sits on its line or the line above; other code may sleep.
  write('tools/ci-e2e-x.sh', 'until curl -sf "$url"; do\n  sleep 1\ndone\n')
  check(names().includes('fixed-sleep'), `flags a bare sleep in e2e code: ${names()}`)
  write('tools/ci-e2e-x.sh', 'until curl -sf "$url"; do\n  sleep 1 # sleep-ok: poll interval\ndone\n')
  write('apps/android/app/src/androidTest/T.kt', '// sleep-ok: the IME animation has no event\nSystemClock.sleep(500)\n')
  write('tools/pr-gate.py', 'time.sleep(30)\n')
  check(!names().includes('fixed-sleep'), `lets a reasoned sleep and other code sleep: ${names()}`)
  for (const path of ['tools/ci-e2e-x.sh', 'apps/android/app/src/androidTest/T.kt', 'tools/pr-gate.py']) rmSync(join(repo, path))
  // What the system writes names the app's locale on its line; a literal one is another language than the app's too.
  const formats = {
    'apps/ios/Kit/Sources/CodyncUI/D.swift': {
      found: ['Text(date.formatted(date: .abbreviated, time: .shortened))', 'let f = DateFormatter()', 'let f = ByteCountFormatter()'],
      passed: ['Text(date.formatted(Date.FormatStyle(date: .abbreviated, locale: locale)))', 'Text(taken.formatted(.time(pattern: .minuteSecond)))', 'let g = DateFormatter() // app-format-ok: reads English'] },
    'apps/android/app/src/main/D.kt': {
      found: ['val a = DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM)', 'DateUtils.getRelativeTimeSpanString(at)', 'val b = DateTimeFormatter.ofPattern("MMM d", Locale.US)',
        'val e = DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT).withLocale(locale)'],
      passed: ['val c = DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM).withLocale(locale)', 'import java.text.DateFormatSymbols', '// app-format-ok: reads English', 'val d = DateTimeFormatter.ofPattern("MMM d", Locale.US)'] },
    'apps/desktop/src/d.ts': {
      found: ['at.toLocaleTimeString()', "new Intl.NumberFormat(undefined, { style: 'unit' })", "at.toLocaleString('en-US')"],
      passed: ["at.toLocaleTimeString(dateLocale, { timeStyle: 'short' })", 'Intl.DateTimeFormat().resolvedOptions().timeZone', 'const dates = new Map<string, Intl.DateTimeFormat>()'] },
    'host/src/tui/d.rs': {
      found: ['at.format("%b %-d")', 'at.format("%-I:%M %p")'],
      passed: ['at.format("%Y-%m-%d %H:%M")', 'day.format_localized(format, language)'] },
    'apps/desktop/src/d.test.ts': { found: [], passed: ['at.toLocaleTimeString()'] },
  }
  for (const [path, { found, passed }] of Object.entries(formats)) write(path, `${[...found, ...passed].join('\n')}\n`)
  const flagged = lint(repo).find(([check]) => check.name === 'app-format')?.[1].map((line) => line.replace(/^.+?:\d+:/, '')).sort()
  check(flagged?.join('\n') === Object.values(formats).flatMap(({ found }) => found).sort().join('\n'), `flags what the system writes in its own language, no more: ${flagged}`)
  for (const path of Object.keys(formats)) rmSync(join(repo, path))
  // The agents' instructions wait for CI through pr-gate.py --watch; a line naming a polling command says why.
  for (const poll of ['gh pr checks 1 --watch', 'gh run watch <id> --exit-status', 'gh event listen --resource x',
    'sleep 60', 'python3 tools/pr-gate.py <n> --wait 540 --approve-ci <sha>', '${gate} 12 --wait 540']) {
    write('.claude/workflows/w.js', `const step = \`run \\\`${poll}\\\` and wait\`\n`)
    check(names().includes('ci-polling'), `flags ${poll} in a workflow: ${names()}`)
  }
  write('.claude/workflows/w.js', '// watch-ok: the rule names what it forbids\nconst RULE = `never gh run watch`\n')
  write('.agents/skills/a/SKILL.md', 'Wait with `python3 tools/pr-gate.py <n> --watch`; then sleep 5 is fine.\n')
  write('docs/guides/g.md', 'Never `sleep 600` in the foreground. <!-- watch-ok: the rule names what it forbids -->\n')
  write('docs/other/g.md', 'gh run watch\n')
  check(!names().includes('ci-polling'), `lets the gate's --watch, a reasoned line and other docs pass: ${names()}`)
  for (const path of ['.claude/workflows/w.js', '.agents/skills/a/SKILL.md', 'docs/guides/g.md', 'docs/other/g.md']) rmSync(join(repo, path))
  // What may take longer than 4 minutes is run by tools/run-long.py, never under a long foreground timeout.
  for (const long of ['timeout 300 npm test', 'timeout 1200 npm run e2e', 'timeout ${seconds} npm run e2e']) {
    write('.claude/workflows/w.js', `const step = \`run \\\`${long}\\\`\`\n`)
    check(names().includes('long-wait'), `flags ${long} in a workflow: ${names()}`)
  }
  write('.claude/workflows/w.js', "const step = 'timeout 120 node plan.mjs, timeout 240 npm test, python3 tools/run-long.py --limit 1200 -- npm test, --timeout 5000'\n")
  check(!names().includes('long-wait'), `lets a short timeout and run-long.py pass: ${names()}`)
  rmSync(join(repo, '.claude/workflows/w.js'))
  // A Maestro flow that waits for a passing notice, or waits under 10 s for something to show, fails; a probe
  // (`optional`), a reasoned short wait, a wait for something to go and a comment naming the notice pass.
  write('apps/maestro/a.yaml', '- runFlow:\n    commands:\n      - assertVisible: "Copied"\n')
  check(names().includes('maestro-transient-text') && !names().includes('maestro-short-wait'), `flags a wait for "Copied": ${names()}`)
  for (const form of ['Copied', "'Copied'", '".*Copied.*"', '"Copied" # the notice']) {
    write('apps/maestro/a.yaml', `- assertVisible: ${form}\n`)
    check(names().includes('maestro-transient-text'), `flags a wait for ${form}: ${names()}`)
  }
  write('apps/maestro/a.yaml', '# "Copied" shows for a moment: the paste proves the copy.\n- extendedWaitUntil:\n    visible: "Remove .*"\n    timeout: 5000\n')
  check(names().includes('maestro-short-wait') && !names().includes('maestro-transient-text'), `flags a 5 s wait for something to show: ${names()}`)
  write('apps/maestro/a.yaml', '- extendedWaitUntil: # the menu\n    visible: "Menu"\n    timeout: 5000\n')
  check(names().includes('maestro-short-wait'), `a comment without wait-ok: excuses nothing: ${names()}`)
  // Maestro counts a wait from the last action: the second of two shares the first one's time.
  const waits = (between, second) => `- tapOn: "Menu"\n- extendedWaitUntil:\n    visible: "One"\n    timeout: 30000\n${between}- extendedWaitUntil:\n    visible: "Two"\n    timeout: ${second}\n`
  for (const [between, second, flagged] of [['', 30000, true], ['- assertVisible: "Three"\n- takeScreenshot: one\n', 35000, true], ['', 40000, false], ['- tapOn: "One"\n', 30000, false]]) {
    write('apps/maestro/a.yaml', waits(between, second))
    check(names().includes('maestro-short-wait') === flagged, `a ${second} ms wait after one of 30000 ms${between ? ' and more' : ''}: ${names()}`)
  }
  // A tap on a bot the flow made, right after the app started, has only Maestro's own 17 seconds.
  const start = '- runFlow:\n    when:\n      platform: iOS\n    commands:\n      - launchApp:\n          appId: x\n          arguments:\n            "-a": true\n'
  const bot = '- tapOn: ${output.bot.name}\n'
  for (const [flow, flagged] of [[start + bot, true], [`- launchApp\n- runScript: x.js\n${bot}`, true], [`- runFlow: subflows/bot-list.yaml\n${bot}`, false],
    [`- runFlow: subflows/start-app.yaml\n${bot}`, true], [`- runFlow: subflows/start-app.yaml\n- runFlow:\n    file: subflows/show-bots.yaml\n${bot}`, false],
    [`${start}- extendedWaitUntil:\n    visible: \${output.bot.name}\n    timeout: 60000\n${bot}`, false], [`${start}- runFlow:\n    file: subflows/open.yaml\n${bot}`, false], [`${start}- tapOn: "Settings"\n${bot}`, false]]) {
    write('apps/maestro/a.yaml', flow)
    check(names().includes('maestro-first-tap') === flagged, `${flagged ? 'flags' : 'lets pass'} ${JSON.stringify(flow)}: ${names()}`)
  }
  // A link waits for the started app's page: iOS gives up on an app that hasn't taken it in 10 seconds.
  const opened = '- openLink:\n    link: app://page\n    optional: true\n'
  const waited = '- extendedWaitUntil:\n    visible: "Home"\n    timeout: 60000\n'
  for (const [flow, flagged] of [[start + opened, true], ['- launchApp\n- openLink: app://page\n', true], [start + waited + opened, false],
    [`${start}- runFlow:\n    file: subflows/open-link.yaml\n`, false], [waited + opened, false]]) {
    write('apps/maestro/a.yaml', flow)
    check(names().includes('maestro-first-link') === flagged, `${flagged ? 'flags' : 'lets pass'} ${JSON.stringify(flow)}: ${names()}`)
  }
  // The rating window comes up after a few sends on the phone, so a flow that sends keeps it away when it starts the app.
  const app = (platform, more = '') => `      - launchApp:\n          appId: com.pokai.Codync.${platform}.dev\n${more}`
  const off = '          arguments:\n            "-reviewInvitationOff": true\n'
  for (const [flow, flagged] of [[`${app('ios')}- tapOn: "Send"\n`, true], [`- launchApp\n- tapOn: Send # it\n`, true], [`${app('ios')}${app('ios', off)}- tapOn:\n    text: "Send"\n`, true],
    [`${app('ios', off)}${app('android')}- tapOn: "Send"\n`, false], [`${app('ios')}- tapOn: "Send feedback"\n`, false]]) {
    write('apps/maestro/a.yaml', flow)
    check(names().includes('maestro-rating-window') === flagged, `${flagged ? 'flags' : 'lets pass'} ${JSON.stringify(flow)}: ${names()}`)
  }
  // Only a start with arguments, permissions or a state of its own is written out, whichever phone they are for.
  for (const [flow, flagged] of [[`${app('ios', off)}${app('android')}`, true], [app('ios'), true], ['- launchApp\n', true], [app('ios', '          stopApp: true\n'), true],
    [`${app('ios', `${off}            "-appLanguage": "it"\n`)}${app('android')}`, false], [`${app('ios')}${app('android', '          stopApp: false\n')}`, false], ['- runFlow: subflows/start-app.yaml\n', false]]) {
    write('apps/maestro/a.yaml', flow)
    check(names().includes('maestro-own-start') === flagged, `${flagged ? 'flags' : 'lets pass'} ${JSON.stringify(flow)}: ${names()}`)
  }
  // Centering a row of a bot's details can leave it behind the iPhone's pinned tabs, so a flow brings it up with
  // show-rows.yaml; a scroll back up, another page and one after the details are closed or left pass.
  const details = '- tapOn: "${output.bot.name}, view details"\n- tapOn: "Settings"\n'
  const centered = (more = '') => `- scrollUntilVisible:\n    element: "Shared folders"\n${more}    centerElement: true\n- tapOn: "Shared folders"\n`
  for (const [flow, flagged] of [[details + centered(), true], [`${details}- runFlow:\n    commands:\n${centered().replace(/^(?=.)/gm, '      ')}`, true],
    [details + centered('    direction: UP\n'), false], [`${details}- tapOn: "Close details"\n${centered()}`, false], [`${details}- runFlow: subflows/bot-list.yaml\n${centered()}`, false], [`${details}- runFlow: subflows/start-app.yaml\n${centered()}`, false],
    [`- tapOn: "Settings"\n${centered()}`, false], [`${details}- scrollUntilVisible:\n    element: "A"\n${centered('    direction: UP\n')}`, false]]) {
    write('apps/maestro/a.yaml', flow)
    check(names().includes('maestro-centered-row') === flagged, `${flagged ? 'flags' : 'lets pass'} ${JSON.stringify(flow)}: ${names()}`)
  }
  // Android's keyboard corrects random letters a flow types, so a tag that is typed is made of digits.
  const typed = '- inputText: ${output.bot.name}\n'
  const [letters, digits] = ['Math.random().toString(36)', 'String(Math.random())']
  const setup = '# maestro-run: setup a-setup.mjs\n'
  const search = (text) => `- runFlow:\n    file: subflows/search.yaml\n    env:\n      TEXT: "${text}"\n`
  write('apps/maestro/subflows/search.yaml', '- tapOn: "Search"\n- inputText: "${TEXT}"\n')
  for (const [flow, tag, flagged, script = 'a.js'] of [[typed, letters, true], ['- inputText: "@${output.name} Hi"\n', letters, true], [typed, digits, false], [`${bot}- inputText: "Hi"\n`, letters, false],
    [`${setup}- inputText: "@\${REX} Hi"\n`, letters, true, 'a-setup.mjs'], [`${setup}- tapOn: "\${REX}"\n- inputText: "Hi"\n`, letters, false, 'a-setup.mjs'],
    [search('${output.tag}'), letters, true], [search('${output.tag}'), digits, false], [bot + search('Hi'), letters, false]]) {
    write('apps/maestro/a.yaml', flow)
    write(`apps/maestro/${script}`, `const tag = ${tag}.slice(2, 6)\n`)
    check(names().includes('maestro-typed-letters') === flagged, `${flagged ? 'flags' : 'lets pass'} ${JSON.stringify(flow)} with ${tag} in ${script}: ${names()}`)
    rmSync(join(repo, 'apps/maestro', script))
  }
  rmSync(join(repo, 'apps/maestro/subflows/search.yaml'))
  write('apps/maestro/a.yaml', [
    '- extendedWaitUntil:\n    visible: "Enjoying .*"\n    timeout: 4000\n    optional: true',
    '# wait-ok: the toast must still be up\n- extendedWaitUntil:\n    visible: "Saved"\n    timeout: 3000',
    '- extendedWaitUntil:\n    notVisible: "Close"\n    timeout: 5000',
    '- extendedWaitUntil: # wait-ok: the sheet closes itself\n    visible: "Gone"\n    timeout: 2000',
    '- assertVisible: ".*Copy path.*"',
    '- tapOn: "Copy path"\n- extendedWaitUntil:\n    visible: "Done"\n    timeout: 10000\n- tapOn: "Close"\n',
  ].join('\n'))
  check(!names().some((name) => name.startsWith('maestro-')), `lets probes, reasoned and long waits pass: ${names()}`)
  for (const byHand of ['maestro --device "<udid>" test --include-tags tasks apps/maestro', 'X=1 maestro test apps/maestro']) {
    write('apps/maestro/a.yaml', `# Runs it:\n#   ${byHand}\nappId: x\n`)
    check(names().includes('maestro-by-hand'), `flags a header with ${byHand}: ${names()}`)
  }
  write('apps/maestro/a.yaml', '# Runs it:\n#   node tools/maestro-run.mjs --flows a.yaml --phones ios\n# maestro-run: alone. It tests what it says.\nappId: x\n')
  check(!names().includes('maestro-by-hand'), `lets the runner's command pass: ${names()}`)
  rmSync(join(repo, 'apps/maestro/a.yaml'))
  // A tool test's git with the caller's GIT_* variables (a hook's point at the real repository), or an identity written
  // into a git config, fails; a cleared environment and a per-command identity pass.
  for (const [file, text] of [
    ['tools/a-test.mjs', "const git = (...a) => execFileSync('git', ['-C', scratch, ...a])\n"],
    ['tools/b/a-test.py', 'git = lambda *a: subprocess.run(["git", "-C", repo, *a], check=True)\n(repo / ".env").write_text("x")\n'],
    ['tools/a-test.mjs', "g('config', " + "'user.email', 't@t')\n"], // split, or this line is a finding itself
    ['tools/a-fixture.mjs', 'git(repo, "config", ' + '"user.name", "t")\n'],
    // The caller's own environment, passed on or spread, or a file that only mentions the prefix, clears nothing.
    ['tools/a-test.mjs', "execFileSync('git', ['-C', scratch, 'init'], { env: process" + ".env })\n"],
    ['tools/a-test.mjs', "spawnSync('git', ['-C', scratch, 'init'], { env: { ...process" + ".env, X: '1' } })\n"],
    ['tools/a-test.py', 'subprocess.run(["git", "-C", repo, "init"], env=os' + '.environ)\n'],
    ['tools/a-test.mjs', "// keys that startsWith('GIT_')\nexecFileSync('git', ['-C', scratch, 'init'])\n"],
  ]) {
    write(file, text)
    check(names().includes('tool-test-git'), `flags ${text.split('\n')[0]}: ${names()}`)
    rmSync(join(repo, file))
  }
  write('tools/a-test.mjs', "const git = (...a) => execFileSync('git', ['-C', scratch, '-c', 'user.name=t', ...a], {\n  env: clean })\n")
  write('tools/a-test.py', 'for name in [n for n in os.environ if n.startswith("GIT_")]:\n    del os.environ[name]\nsubprocess.run(["git", "-C", repo, "init"])\n')
  check(!names().includes('tool-test-git'), `a cleared environment and a per-command identity pass: ${names()}`)
  for (const path of ['tools/a-test.mjs', 'tools/a-test.py']) rmSync(join(repo, path))
  // A check on package code turned off, in a workflow, a script or a guide.
  for (const [file, text] of [
    ['.github/workflows/k.yml', 'run: xcodebuild test -skipPackagePluginValidation -scheme Kit\n'],
    ['apps/ci_scripts/ci_post_clone.sh', 'defaults write com.apple.dt.Xcode IDESkipMacroFingerprintValidation -bool YES\n'],
    ['docs/guides/x.md', 'Run `swift build -c release --disable-sandbox`.\n'],
  ]) {
    write(file, text)
    check(names().includes('package-checks-off'), `flags ${text.trim()}: ${names()}`)
    git('add', '-f', file)
    check(names({ staged: true }).includes('package-checks-off'), `flags it staged: ${names({ staged: true })}`)
    git('rm', '-q', '--cached', file)
    rmSync(join(repo, file))
  }
  // A CI step that would save a cache: only rust-cache-save.yml's may.
  const uses = (action, ...inputs) => `      - uses: ${action}@${'a'.repeat(40)} # v1\n${inputs.length ? '        with:\n' : ''}${inputs.map((input) => `          ${input}\n`).join('')}`
  const readOnly = ['shared-key: host-test', 'save-if: false']
  for (const [steps, flagged] of [
    [uses('Swatinem/rust-cache', 'workspaces: host', ...readOnly), false],
    [uses('Swatinem/rust-cache', 'shared-key: host-test'), true],
    [uses('Swatinem/rust-cache', 'shared-key: host-test', "save-if: ${{ github.event_name == 'schedule' }}"), true],
    // Read only, but one nobody saves.
    [uses('Swatinem/rust-cache', 'save-if: false'), true],
    // The step after it isn't this one's, a comment on it is no input, and the inputs may come first.
    [uses('Swatinem/rust-cache', 'shared-key: a') + uses('Swatinem/rust-cache', ...readOnly), true],
    [uses('Swatinem/rust-cache', 'shared-key: a', '# save-if: false'), true],
    [`      - name: Cache\n        with:\n          shared-key: a\n          save-if: false # Saved on dev.\n        uses: Swatinem/rust-cache@${'a'.repeat(40)}\n`, false],
    [uses('gradle/actions/setup-gradle', 'cache-provider: basic'), true],
    [uses('gradle/actions/setup-gradle', 'cache-read-only: true'), false],
    [uses('gradle/actions/setup-gradle', "cache-read-only: ${{ github.ref != 'refs/heads/dev' }}"), false],
    [uses('actions/setup-node', 'node-version: 24', 'cache: npm'), true],
    [uses('actions/setup-node', 'node-version: 24', 'package-manager-cache: false'), false],
    [uses('astral-sh/setup-uv'), true],
    [uses('astral-sh/setup-uv', 'enable-cache: false'), false],
    [uses('actions/cache', 'path: x'), true],
    [uses('actions/cache/restore', 'path: x'), false],
  ]) {
    write('.github/workflows/c.yml', `jobs:\n  a:\n    steps:\n${steps}      - run: x\n`)
    const found = lint(repo, { only: 'cache-read-only' }).flatMap(([, lines]) => lines)
    check(flagged ? found.length === 1 && found[0].startsWith('.github/workflows/c.yml:4:') : !found.length, `${flagged ? 'flags' : 'lets pass'} ${JSON.stringify(steps)}: ${found}`)
  }
  rmSync(join(repo, '.github/workflows/c.yml'))
  write('.github/workflows/rust-cache-save.yml', `jobs:\n  a:\n    steps:\n${uses('Swatinem/rust-cache', 'shared-key: a')}`)
  check(!lint(repo, { only: 'cache-read-only' }).length, 'the workflow that saves may')
  rmSync(join(repo, '.github/workflows/rust-cache-save.yml'))
  // The copies the ChatGPT app makes of Claude Code's skills are ignored, a skill of ours in the same folder never.
  const copies = (options) => lint(repo, { only: 'skill-copies', ...options }).flatMap(([, found]) => found)
  write('.claude/skills/animate/SKILL.md', 'x\n')
  check(copies().join() === '.gitignore: /.agents/skills/animate/ is missing', `flags a skill whose copy isn't ignored: ${copies()}`)
  git('add', '.claude/skills')
  check(copies({ staged: true }).length === 1, `flags it staged: ${copies({ staged: true })}`)
  write('.agents/skills/animate/SKILL.md', 'x\n')
  for (const staged of [false, true]) check(copies({ staged }).length === 1, `flags it once the app has copied it: ${copies({ staged })}`)
  write('.gitignore', '/.agents/skills/animate/\n')
  check(!copies().length, `lets an ignored copy pass: ${copies()}`)
  git('add', '.gitignore')
  check(!copies({ staged: true }).length, `lets it pass staged: ${copies({ staged: true })}`)
  git('add', '-f', '.agents/skills/animate/SKILL.md')
  for (const staged of [false, true]) check(copies({ staged }).join() === '.gitignore: /.agents/skills/animate/ is a skill of ours', `flags a line that hides our own skill: ${copies({ staged })}`)
  write('.gitignore', '')
  git('add', '.gitignore')
  for (const staged of [false, true]) check(!copies({ staged }).length, `lets a skill both agents have pass: ${copies({ staged })}`)
  write('.agents/skills/install/SKILL.md', 'x\n')
  link('.claude/skills/install', '../../.agents/skills/install')
  check(!copies().length, `lets a skill Claude Code only links to pass: ${copies()}`)
  git('rm', '-rqf', '--cached', '.claude', '.agents', '.gitignore')
  for (const made of ['.claude', '.agents', '.gitignore']) rmSync(join(repo, made), { recursive: true })
  // PowerShell with an encoded command, in what users install only.
  const encoded = `run('powershell', ['-Encoded${'Command'}', script])\n`
  write('docs/x.ts', encoded)
  check(!names().includes('encoded-powershell'), `lets other files name it: ${names()}`)
  rmSync(join(repo, 'docs/x.ts'))
  write('apps/desktop/src/main/x.ts', encoded)
  check(names().includes('encoded-powershell'), `flags an encoded PowerShell command: ${names()}`)
  rmSync(join(repo, 'apps/desktop/src/main/x.ts'))
  // Images and videos: only in the asset folders of media-policy.json, under its size limit.
  write('docs/shot.png', 'x')
  check(names().includes('committed-media'), `flags a screenshot: ${names()}`)
  check(!names({ staged: true }).includes('committed-media'), 'staged leaves out an unstaged one')
  git('add', '-f', 'docs/shot.png')
  rmSync(join(repo, 'docs/shot.png'))
  check(names({ staged: true }).includes('committed-media'), `flags a staged screenshot: ${names({ staged: true })}`)
  git('rm', '-q', '--cached', 'docs/shot.png')
  write('web/public/a.png', 'x')
  check(!names().includes('committed-media'), `an asset folder passes: ${names()}`)
  write('web/public/a.png', 'x'.repeat(1000001))
  check(names().includes('committed-media'), `flags a picture past the size limit: ${names()}`)
  git('add', 'web/public/a.png')
  write('web/public/a.png', 'x')
  check(names({ staged: true }).includes('committed-media'), 'staged measures the index, not the working tree')
  git('rm', '-qf', '--cached', 'web/public/a.png')
  rmSync(join(repo, 'web/public/a.png'))
  // A CLAUDE.md anywhere fails, whatever it holds: Claude Code would read it instead of the AGENTS.md beside it.
  for (const [what, make] of [
    ['an import', () => write('CLAUDE.md', '@AGENTS.md\n')],
    ['a link to AGENTS.md', () => link('CLAUDE.md', 'AGENTS.md')],
    ['a nested file', () => write('web/CLAUDE.md', 'rule\n')],
  ]) {
    make()
    check(names().join() === 'no-claude-md,suppress-reason,tracing-error-format', `flags ${what}: ${names()}`)
    for (const path of ['CLAUDE.md', 'web/CLAUDE.md']) rmSync(join(repo, path), { force: true })
  }
  // The root file has a byte limit of its own, and a folder's counts with every file above it, as Codex reads them.
  const agentSizes = () => lint(repo).find(([check]) => check.name === 'agent-file-size')?.[1].join('; ') ?? ''
  write('AGENTS.md', 'r'.repeat(12_800))
  write('web/AGENTS.md', 'r'.repeat(10_000))
  write('web/app/AGENTS.md', 'r'.repeat(9_968))
  check(agentSizes() === '', `files at their limits pass: ${agentSizes()}`)
  write('web/app/AGENTS.md', 'r'.repeat(9_969))
  check(agentSizes() === 'AGENTS.md + web/AGENTS.md + web/app/AGENTS.md: 32769 bytes (limit 32768)', `adds up a folder's chain: ${agentSizes()}`)
  rmSync(join(repo, 'web/app/AGENTS.md'))
  write('AGENTS.md', 'r'.repeat(12_801))
  check(agentSizes() === 'AGENTS.md: 12801 bytes (limit 12800)', `measures the root file: ${agentSizes()}`)
  write('web/AGENTS.md', 'rule\n')
  write('AGENTS.md', 'rule\n'.repeat(111))
  check(names().join() === 'agent-file-length,suppress-reason,tracing-error-format', `the working tree, new files too: ${names()}`)
  check(names({ staged: true }).length === 0, `staged reads the index, not the working tree: ${names({ staged: true })}`)

  write('apps/project.yml', 'CURRENT_PROJECT_VERSION: 25\n')
  git('add', '-A')
  check(names().join() === 'agent-file-length,suppress-reason,tracing-error-format', `tracked files: ${names()}`)
  check(names({ staged: true }).join() === 'agent-file-length,build-number,suppress-reason,tracing-error-format', `staged: ${names({ staged: true })}`)

  // A commit is checked on its own files: violations already in the tree (say, merged without the hook) don't block it.
  git('-c', 'user.email=t@t', '-c', 'user.name=t', 'commit', '-qm', 'violations')
  write('docs.md', 'text\n')
  git('add', 'docs.md')
  check(names({ staged: true }).length === 0, `staged checks only the commit's files: ${names({ staged: true })}`)
  check(names().join() === 'agent-file-length,suppress-reason,tracing-error-format', `the whole tree still fails: ${names()}`)
  write('AGENTS.md', 'rule\n'.repeat(112))
  git('add', 'AGENTS.md')
  check(names({ staged: true }).join() === 'agent-file-length', `a staged agent file is measured: ${names({ staged: true })}`)
  write('web/CLAUDE.md', 'rule\n')
  git('add', 'web/CLAUDE.md')
  check(names({ staged: true }).join() === 'agent-file-length,no-claude-md', `a staged CLAUDE.md is flagged: ${names({ staged: true })}`)
  git('rm', '-q', '--cached', 'web/CLAUDE.md')
  rmSync(join(repo, 'web/CLAUDE.md'))

  // A merge brings in files checked when they landed: only one that differs from both sides counts.
  git('-c', 'user.email=t@t', '-c', 'user.name=t', 'commit', '-qm', 'long')
  git('checkout', '-qb', 'side', 'HEAD~2')
  write('host/src/d.rs', 'tracing::warn!(%error, "x");\n')
  git('add', '-A')
  git('-c', 'user.email=t@t', '-c', 'user.name=t', 'commit', '-qm', 'side')
  git('checkout', '-q', '-')
  git('-c', 'user.email=t@t', '-c', 'user.name=t', 'merge', '-q', '--no-commit', '--no-ff', 'side')
  check(names({ staged: true }).length === 0, `a clean merge passes: ${names({ staged: true })}`)
  const page = 'docs/plans/sample.md'
  const samples = [
    "## Owner's words",
    'The maintainer’s prompt (2030-01-01):',
    'Original user prompt: example',
    'Decided (「sample」)',
    '> User wrote: “sample”',
    '<user_message id="sample">sample</user_message>',
    '使用者原話：sample',
    '使用者說：sample',
    '> User: sample',
    "**User’s prompt:** sample",
  ]
  write(page, samples.join('\n'))
  git('add', page)
  write(page, 'The user selects 「Save」. Example XML: `<user_message>`.\n> Example: Sort by date.\n')
  const matches = lint(repo, { staged: true }).find(([rule]) => rule.name === 'docs-raw-prompt')?.[1]
  check(matches?.join() === samples.map((_, i) => `${page}:${i + 1}`).join(), 'flag staged prompts without printing them')
  check(!names().includes('docs-raw-prompt'), 'accept technical descriptions and example text in the working tree')
} finally {
  rmSync(repo, { recursive: true, force: true })
}

if (failures) {
  console.error(`${failures} check(s) failed`)
  process.exit(1)
}
console.log('repo lint: all checks passed')
