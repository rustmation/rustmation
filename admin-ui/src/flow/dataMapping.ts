export const DATA_FIELD = 'application/x-rustmation-field'

export type DataField = { path: string; label: string; depth: number; type: string }

export function dataFields(items: unknown[]): DataField[] {
  const fields = new Map<string, DataField>()
  function visit(value: unknown, path: string, depth: number) {
    if (depth > 6 || value === null || typeof value !== 'object') return
    const children = Array.isArray(value) ? Object.entries(value.slice(0, 3)) : Object.entries(value)
    for (const [name, child] of children) {
      if (fields.size >= 120) break
      const segment = Array.isArray(value) ? `[${name}]` : /^[A-Za-z_]\w*$/.test(name) ? `.${name}` : `[${JSON.stringify(name)}]`
      const next = path + segment
      const type = child === null ? 'null' : Array.isArray(child) ? 'array' : typeof child
      if (!fields.has(next)) fields.set(next, { path: next, label: name, depth, type })
      visit(child, next, depth + 1)
    }
  }
  for (const item of items) visit(item, '$json', 0)
  return [...fields.values()]
}

export function dragDataField(event: DragEvent, field: DataField) {
  if (!event.dataTransfer) return
  const expression = `{{ ${field.path} }}`
  event.dataTransfer.effectAllowed = 'copy'
  event.dataTransfer.setData(DATA_FIELD, expression)
  event.dataTransfer.setData('text/plain', expression)
}

export function allowMapping(event: DragEvent, enabled: boolean) {
  if (enabled && event.dataTransfer?.types.includes(DATA_FIELD)) {
    event.preventDefault()
    event.dataTransfer.dropEffect = 'copy'
  }
}

export function insertMapping(event: DragEvent, current: unknown, enabled: boolean): string | undefined {
  const expression = enabled ? event.dataTransfer?.getData(DATA_FIELD) : ''
  if (!expression) return
  event.preventDefault()
  event.stopPropagation()
  if (typeof current !== 'string' || !current) return expression
  const input = event.target
  if (input instanceof HTMLTextAreaElement || input instanceof HTMLInputElement) {
    const start = input.selectionStart ?? current.length
    const end = input.selectionEnd ?? start
    return current.slice(0, start) + expression + current.slice(end)
  }
  return current + expression
}
