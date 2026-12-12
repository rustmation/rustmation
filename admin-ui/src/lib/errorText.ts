export type ErrorDetail = { label: string; value: string }

export function errorPreview(message: string) {
  const text = message.trim()
  const firstLine = text.split(/\r\n?|\n/, 1)[0] ?? ''
  const shortened = firstLine.length > 160 || firstLine !== text
  return { text: shortened ? `${firstLine.slice(0, 160).trimEnd()}…` : firstLine, shortened }
}

export function errorReport(title: string, message: string, details: readonly ErrorDetail[]): string {
  return [title, message, ...details.map(({ label, value }) => `${label}: ${value}`)]
    .filter(Boolean).join('\n\n')
}
