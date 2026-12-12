const start = '{{ ('
const end = ') }}'
export const MAX_EXPRESSION_BYTES = 16_384

export function fixedValue(value: unknown): unknown {
  if (typeof value !== 'string' || !value.startsWith(start) || !value.endsWith(end)) return value
  try {
    const text: unknown = JSON.parse(value.slice(start.length, -end.length))
    if (typeof text === 'string' && text.includes('{{') && fixedSource(text) === value) return text
  } catch {
    // This is an ordinary expression.
  }
  return value
}

export function fixedSource(value: string, beforePlaceholder = false) {
  return value.includes('{{') || (beforePlaceholder && value.endsWith('{'))
    ? `${start}${JSON.stringify(value)}${end}`
    : value
}

export function isExpression(value: unknown): value is string {
  return typeof value === 'string' && value.includes('{{') && fixedValue(value) === value
}
