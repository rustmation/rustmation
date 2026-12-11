// Tolerant JSON tokenizer for syntax highlighting. Text that is not JSON (or only partly,
// e.g. while typing) still renders: unknown characters become `plain` tokens.

export type JsonTokenKind = 'key' | 'string' | 'number' | 'boolean' | 'null' | 'punct' | 'plain'
export type JsonToken = { text: string; kind: JsonTokenKind }

/** Above this size the text is returned as one plain token to keep rendering cheap. */
export const HIGHLIGHT_LIMIT = 512 * 1024

const NUMBER = /-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?/y
const WORD = /(?:true|false|null)(?![\w$])/y

export function jsonTokens(text: string): JsonToken[] {
  if (text.length > HIGHLIGHT_LIMIT) return text ? [{ text, kind: 'plain' }] : []
  const tokens: JsonToken[] = []
  const push = (value: string, kind: JsonTokenKind) => {
    const last = tokens[tokens.length - 1]
    if (last && last.kind === kind && (kind === 'plain' || kind === 'punct')) last.text += value
    else tokens.push({ text: value, kind })
  }
  let i = 0
  while (i < text.length) {
    const ch = text[i]!
    if (ch === '"') {
      let j = i + 1
      while (j < text.length && text[j] !== '"' && text[j] !== '\n') j += text[j] === '\\' ? 2 : 1
      if (text[j] === '"') j++
      j = Math.min(j, text.length)
      let k = j
      while (k < text.length && (text[k] === ' ' || text[k] === '\t')) k++
      push(text.slice(i, j), text[k] === ':' ? 'key' : 'string')
      i = j
      continue
    }
    if ('{}[],:'.includes(ch)) {
      push(ch, 'punct')
      i++
      continue
    }
    if (ch === '-' || (ch >= '0' && ch <= '9')) {
      NUMBER.lastIndex = i
      const m = NUMBER.exec(text)
      if (m) {
        push(m[0], 'number')
        i += m[0].length
        continue
      }
    }
    if (ch === 't' || ch === 'f' || ch === 'n') {
      WORD.lastIndex = i
      const m = WORD.exec(text)
      if (m && !/[\w$]/.test(text[i - 1] ?? '')) {
        push(m[0], m[0] === 'null' ? 'null' : 'boolean')
        i += m[0].length
        continue
      }
    }
    push(ch, 'plain')
    i++
  }
  return tokens
}

/** Pretty-prints a value as JSON; strings that already hold JSON are re-indented. */
export function formatJson(value: unknown): string {
  if (typeof value === 'string') {
    try {
      return JSON.stringify(JSON.parse(value), null, 2)
    } catch {
      return value
    }
  }
  try {
    return JSON.stringify(value, null, 2) ?? String(value)
  } catch {
    return String(value)
  }
}
