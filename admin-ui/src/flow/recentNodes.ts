// Recently added node types, kept per browser.
import { ref } from 'vue'

export const RECENT_LIMIT = 6
const KEY = 'rustmation.recentNodeTypes'

/** Moves `type` to the front and caps the list. */
export function pushRecent(list: readonly string[], type: string, limit = RECENT_LIMIT): string[] {
  return [type, ...list.filter((t) => t !== type)].slice(0, limit)
}

function load(): string[] {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(KEY) ?? '[]')
    return Array.isArray(value) ? value.filter((t): t is string => typeof t === 'string').slice(0, RECENT_LIMIT) : []
  } catch {
    return []
  }
}

export const recentNodeTypes = ref<string[]>(load())

export function rememberNodeType(type: string) {
  recentNodeTypes.value = pushRecent(recentNodeTypes.value, type)
  try {
    localStorage.setItem(KEY, JSON.stringify(recentNodeTypes.value))
  } catch {
    // Storage may be full or disabled; the list then lasts for this page only.
  }
}
