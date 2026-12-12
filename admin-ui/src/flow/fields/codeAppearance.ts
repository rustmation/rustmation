import { HighlightStyle, syntaxHighlighting } from '@codemirror/language'
import { EditorView } from '@codemirror/view'
import { tags } from '@lezer/highlight'

// CSS variables update existing views without replacing the document, selection, or history.
export const codeAppearance = [
  EditorView.theme({
    '&': { color: 'var(--foreground)', backgroundColor: 'var(--background)' },
    '&.cm-focused': { outline: '2px solid var(--ring)', outlineOffset: '-2px' },
    '.cm-content': { caretColor: 'var(--foreground)' },
    '.cm-cursor': { borderLeftColor: 'var(--foreground)' },
    '.cm-tooltip': {
      color: 'var(--popover-foreground)',
      backgroundColor: 'var(--popover)',
      borderColor: 'var(--border)',
    },
    '.cm-tooltip-autocomplete > ul > li[aria-selected]': {
      color: 'var(--accent-foreground)',
      backgroundColor: 'var(--accent)',
    },
    '.cm-matchingBracket': { outline: '1px solid var(--ring)', backgroundColor: 'var(--accent)' },
  }),
  syntaxHighlighting(HighlightStyle.define([
    { tag: [tags.keyword, tags.bool, tags.null], color: 'var(--json-literal)' },
    { tag: [tags.string, tags.regexp], color: 'var(--json-string)' },
    { tag: [tags.number, tags.atom], color: 'var(--json-number)' },
    { tag: [tags.propertyName, tags.function(tags.variableName)], color: 'var(--json-key)' },
    { tag: tags.comment, color: 'var(--muted-foreground)', fontStyle: 'italic' },
    { tag: tags.invalid, color: 'var(--destructive)' },
  ])),
]

export const expressionAppearance = syntaxHighlighting(HighlightStyle.define([
  { tag: tags.variableName, color: 'var(--json-key)' },
  { tag: tags.function(tags.variableName), fontWeight: '600' },
  { tag: tags.operator, color: 'var(--muted-foreground)' },
  { tag: tags.meta, color: 'var(--json-literal)', fontWeight: '600' },
]))
