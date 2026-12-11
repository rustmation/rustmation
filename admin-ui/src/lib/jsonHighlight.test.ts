import { describe, expect, it } from 'vitest'

import { HIGHLIGHT_LIMIT, formatJson, jsonTokens } from './jsonHighlight'

const kinds = (text: string) => jsonTokens(text).filter((t) => t.text.trim()).map((t) => `${t.kind}:${t.text.trim()}`)

describe('JSON highlighting', () => {
  it('tells keys from string values and colours literals', () => {
    expect(kinds('{"name": "Ada", "age": -4.2e3, "ok": true, "x": null}')).toEqual([
      'punct:{', 'key:"name"', 'punct::', 'string:"Ada"', 'punct:,', 'key:"age"', 'punct::', 'number:-4.2e3',
      'punct:,', 'key:"ok"', 'punct::', 'boolean:true', 'punct:,', 'key:"x"', 'punct::', 'null:null', 'punct:}',
    ])
  })

  it('handles escapes and keeps every character', () => {
    const text = '["a \\"quoted\\" word", 12]'
    expect(jsonTokens(text).map((t) => t.text).join('')).toBe(text)
    expect(kinds(text)[1]).toBe('string:"a \\"quoted\\" word"')
  })

  it('tolerates partial or non-JSON text', () => {
    const text = '{"open": "unterminated\nnotnull truex'
    expect(jsonTokens(text).map((t) => t.text).join('')).toBe(text)
    expect(kinds('notnull truex')).toEqual(['plain:notnull truex'])
  })

  it('skips highlighting very large text', () => {
    expect(jsonTokens('1'.repeat(HIGHLIGHT_LIMIT + 1))).toHaveLength(1)
  })

  it('pretty-prints values and JSON strings', () => {
    expect(formatJson({ a: 1 })).toBe('{\n  "a": 1\n}')
    expect(formatJson('{"a":1}')).toBe('{\n  "a": 1\n}')
    expect(formatJson('plain text')).toBe('plain text')
  })
})
