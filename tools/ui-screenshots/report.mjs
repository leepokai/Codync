// What a comparison (compare.mjs) says, in words: the page a person opens, and the Markdown of a pull request's comments.
// It needs no package: the job that writes the comment installs nothing.

export const ciPlatforms = { desktop: 'Desktop', android: 'Android' }
export const platforms = { ...ciPlatforms, ios: 'iPhone' }

/** Screen names come from file names: nothing but plain words reaches the page or a comment. */
const plain = (name) => String(name).replace(/[^\w ./-]/g, '_')
const percent = (share) => (share < 0.0001 ? '<0.01%' : `${(share * 100).toFixed(2)}%`)
const short = (sha) => plain(sha ?? '').slice(0, 8)
const remark = ({ note }) => (note ? ` ${plain(note)}` : '')
export const themeOf = (name) => name.split('/')[0]
export const screenOf = (name) => name.split('/').slice(1).join('/')

export const different = ({ changed, added, removed }) => changed.length + added.length + removed.length > 0

/** What happened to each screen, its themes together: `{ screen, themes: { light: '1.20%', dark: 'new' } }`, the biggest change first. */
function screens({ changed, added, removed }) {
  const all = new Map()
  const note = (name, what) => {
    const screen = plain(screenOf(name))
    all.set(screen, { ...all.get(screen), [plain(themeOf(name))]: what })
  }
  for (const { name, share } of changed) note(name, percent(share))
  for (const name of added) note(name, 'new')
  for (const name of removed) note(name, 'gone')
  return [...all].map(([screen, themes]) => ({ screen, themes }))
}

export const headline = ({ platform, same, changed, added, removed }) => {
  const parts = [[changed, 'changed'], [added, 'new'], [removed, 'gone']].filter(([list]) => list.length).map(([list, what]) => `${list.length} ${what}`)
  return `${platforms[platform]} screens: ${parts.length ? `${parts.join(', ')}, ` : 'none changed, '}${plain(same)} the same`
}

/** What changed on a platform, as a table: the job's summary, and a part of the pull request's comment. */
export function markdown(report, link) {
  const rows = screens(report)
  const themes = [...new Set(rows.flatMap((row) => Object.keys(row.themes)))].sort().reverse()
  const line = (...cells) => `| ${cells.join(' | ')} |`
  const table = rows.length
    ? [line('Screen', ...themes), line('---', ...themes.map(() => '---')), ...rows.map((row) => line(`\`${row.screen}\``, ...themes.map((t) => row.themes[t] ?? ''))), '']
    : []
  return [
    `### ${headline(report)}`,
    '',
    ...(link && rows.length ? [`**[Before and after, side by side](${link})** (one page; sign in to GitHub to open it)`, ''] : []),
    ...(rows.length > 12 ? ['<details><summary>Every screen that changed</summary>', '', ...table, '</details>', ''] : table),
    `Compared \`${short(report.before)}\` with \`${short(report.after)}\`. A number is the share of the picture that changed.${remark(report)}`,
    '',
  ].join('\n')
}

const opening = (explained) => `<!-- ui-screenshots${explained ? '-explained' : ''}`
/** The first line of a comment about changed screens: which changes it lists or, `explained`, says the reason of. tools/pr-gate.py reads both. */
export const marker = (reports, explained = false) => `${opening(explained)}${reports.map(({ platform, digest }) => ` ${platform}:${digest}`).join('')} -->`
/** Whether a comment starts with that line. */
export const marked = (body, explained = false) => body.startsWith(opening(explained))

const STYLE = `
:root { color-scheme: light dark; font: 14px/1.5 -apple-system, "Segoe UI", system-ui, sans-serif }
body { margin: 0 auto; max-width: 1800px; padding: 24px }
h1 { font-size: 20px; margin: 0 } h2 { font-size: 16px; margin: 32px 0 8px } small { font-weight: 400; opacity: .7 }
nav { columns: 260px; margin: 16px 0 } nav a { display: block; color: inherit }
.pair { display: grid; grid-template-columns: repeat(auto-fit, minmax(320px, 1fr)); gap: 12px }
figure { margin: 0 } figcaption { opacity: .7 } img { max-width: 100%; display: block; border: 1px solid color-mix(in srgb, currentColor 20%, transparent); cursor: pointer }
.both { position: relative; width: fit-content; background: #000; filter: brightness(6) } .both img { border: 0; cursor: auto } .both img + img { position: absolute; inset: 0; mix-blend-mode: difference }
dialog { max-width: 98vw; max-height: 98vh; padding: 12px; border: 0 } dialog img { max-height: 90vh; margin: auto }`
// A click opens the picture large; each click then swaps before and after in place, where a small shift is easiest to see.
const SCRIPT = `
const box = document.querySelector('dialog'), big = box.querySelector('img'), name = box.querySelector('p')
let shown = [], at = 0
const show = () => { big.src = shown[at].src; name.textContent = shown[at].alt + (shown.length > 1 ? ' (click or press space to swap)' : '') }
const swap = () => { at = (at + 1) % shown.length; show() }
document.querySelectorAll('.pair').forEach((pair) => pair.querySelectorAll('img').forEach((img, i, all) => img.addEventListener('click', () => { shown = [...all]; at = i; show(); box.showModal() })))
big.addEventListener('click', swap)
box.addEventListener('keydown', (e) => { if (e.key === ' ') { e.preventDefault(); swap() } })
document.querySelectorAll('details').forEach((more) => more.addEventListener('toggle', () => {
  if (!more.querySelector('.both')) more.append(Object.assign(document.createElement('div'), { className: 'both' }))
  more.lastChild.replaceChildren(...[...more.previousElementSibling.querySelectorAll('img')].map((img) => img.cloneNode()))
}))`

/** The report as one page; `read(side, name)` gives a picture's bytes. */
export function html(report, read) {
  const image = (side, name, label) => `<figure><img alt="${plain(name)}, ${label}" src="data:image/png;base64,${read(side, name).toString('base64')}"><figcaption>${label}</figcaption></figure>`
  const section = (name, note, figures, more = '') => `<section id="${plain(name)}"><h2>${plain(screenOf(name))} <small>${plain(themeOf(name))}, ${note}</small></h2><div class="pair">${figures}</div>${more}</section>`
  const sections = [
    ...report.changed.map(({ name, share }) => section(name, `${percent(share)} changed`, image('before', name, 'before') + image('after', name, 'after'), '<details><summary>What differs, lit up</summary></details>')),
    ...report.added.map((name) => section(name, 'new', image('after', name, 'after'))),
    ...report.removed.map((name) => section(name, 'gone', image('before', name, 'before'))),
  ]
  const links = [...report.changed.map((c) => c.name), ...report.added, ...report.removed].map((name) => `<a href="#${plain(name)}">${plain(name)}</a>`)
  return `<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>${headline(report)}</title><style>${STYLE}</style>
<h1>${headline(report)}</h1><p>Before: ${short(report.before)}. After: ${short(report.after)}.${remark(report)}</p><nav>${links.join('')}</nav>
${sections.join('\n')}
<dialog><p></p><img alt=""></dialog><script>${SCRIPT}</script></html>
`
}
