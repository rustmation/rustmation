import { create } from '@bufbuild/protobuf'
import { acceptCompletion, autocompletion, startCompletion } from '@codemirror/autocomplete'
import { EditorView } from '@codemirror/view'
import { describe, expect, it, vi } from 'vitest'

import { ExpressionFunctionSchema } from '@/gen/wormation/v1/flow_pb'
import { expressionCompletion } from './expressionLanguage'

const functions = [
  create(ExpressionFunctionSchema, {
    name: 'toJson', signature: 'toJson(value)', methodSignature: 'toJson()', group: 'Types',
  }),
  create(ExpressionFunctionSchema, {
    name: 'join', signature: 'join(array, separator?)', methodSignature: 'join(separator?)', group: 'Arrays',
  }),
  create(ExpressionFunctionSchema, { name: 'now', signature: 'now()', group: 'Dates' }),
]

describe('Expression function completion', () => {
  it.each([
    ['{{ toJ| }}', '{{ toJson(|) }}'],
    ['{{ upper(toJ|) }}', '{{ upper(toJson(|)) }}'],
    ['{{ toJ|($json) }}', '{{ toJson(|$json) }}'],
    ['{{ toJ|son|($json) }}', '{{ toJson(|$json) }}'],
    ['{{ $json.toJ| }}', '{{ $json.toJson()| }}'],
    ['{{ $input.jo| }}', '{{ $input.join(|) }}'],
    ['{{ no| }}', '{{ now()| }}'],
  ])('completes %s as %s (| marks the cursor or selection)', async (before, after) => {
    const anchor = before.indexOf('|')
    const end = before.indexOf('|', anchor + 1)
    const view = new EditorView({
      doc: before.replaceAll('|', ''),
      selection: { anchor, head: end === -1 ? anchor : end - 1 },
      extensions: autocompletion({
        override: [(context) => expressionCompletion(context, functions, [], [])],
        interactionDelay: 0,
      }),
    })
    try {
      expect(startCompletion(view)).toBe(true)
      await vi.waitFor(() => expect(acceptCompletion(view)).toBe(true))
      expect(view.state.doc.toString()).toBe(after.replace('|', ''))
      expect(view.state.selection.main.anchor).toBe(after.indexOf('|'))
    } finally {
      view.destroy()
    }
  })
})
