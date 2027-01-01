import { defaultKeymap, history, historyKeymap, indentWithTab } from '@codemirror/commands'
import { javascript } from '@codemirror/lang-javascript'
import { HighlightStyle, syntaxHighlighting } from '@codemirror/language'
import { countColumn, EditorState } from '@codemirror/state'
import { Decoration, EditorView, keymap, lineNumbers } from '@codemirror/view'
import { tags } from '@lezer/highlight'
import { useEffect, useRef } from 'react'
import { useTr } from '../../lib/use-language'

const highlight = HighlightStyle.define([
  { tag: [tags.keyword, tags.bool, tags.number], color: 'var(--accent)' },
  { tag: tags.string, color: 'var(--added)' },
  { tag: tags.comment, color: 'var(--secondary)', fontStyle: 'italic' },
])

// Give continuation lines a hanging indent. The document, selection and clipboard stay untouched.
const wrapIndent = EditorView.decorations.compute(['doc'], (state) => {
  const lines = []
  for (let n = 1; n <= state.doc.lines; n++) {
    const line = state.doc.line(n)
    if (!line.length) continue
    const spaces = /^\s*/.exec(line.text)?.[0] ?? ''
    const indent = Math.min(16, countColumn(spaces, state.tabSize) + 2)
    const style = `padding-inline-start: calc(8px + ${indent}ch); text-indent: -${indent}ch`
    lines.push(Decoration.line({ attributes: { style } }).range(line.from))
  }
  return Decoration.set(lines)
})

export interface ScriptDraft {
  id: string
  revision: number
  source: string
  readOnly?: boolean
  line?: number
  text: string
}

export function WorkflowScriptEditor({ draft, saving }: { draft: ScriptDraft; saving: boolean }) {
  const mount = useRef<HTMLDivElement>(null)
  const label = useTr()('Script')
  useEffect(() => {
    if (!mount.current) return
    const state = EditorState.create({
      doc: draft.text,
      extensions: [
        EditorState.readOnly.of(!!draft.readOnly), EditorView.editable.of(!draft.readOnly),
        javascript(), lineNumbers(), history(), EditorState.tabSize.of(2),
        EditorView.contentAttributes.of({ 'aria-label': label, spellcheck: 'false' }),
        keymap.of([...defaultKeymap, ...historyKeymap, indentWithTab]),
        EditorView.lineWrapping, wrapIndent, syntaxHighlighting(highlight),
        EditorView.updateListener.of((update) => {
          if (!update.docChanged) return
          const text = update.state.doc.toString()
          draft.text = text === draft.source.replace(/\r\n?/g, '\n') ? draft.source
            : draft.source.includes('\r\n') ? text.replaceAll('\n', '\r\n') : text
        }),
      ],
    })
    const view = new EditorView({ state, parent: mount.current })
    if (draft.line && draft.line <= state.doc.lines) {
      const line = state.doc.line(draft.line)
      view.dispatch({ selection: { anchor: line.from, head: line.to }, effects: EditorView.scrollIntoView(line.from, { y: 'center' }) })
    }
    view.focus()
    return () => view.destroy()
  }, [draft, label])
  return <div inert={saving} ref={mount} className="workflow-script" />
}
