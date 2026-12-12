import type { LocationQueryValue, RouteLocationRaw } from 'vue-router'

const maxAncestors = 10
const flowIdPattern = /^[\da-f]{8}-(?:[\da-f]{4}-){3}[\da-f]{12}$/i

export function flowBreadcrumbTrail(via: LocationQueryValue | LocationQueryValue[] | undefined, currentId: string): string[] {
  const entries = Array.isArray(via) ? via : [via]
  if (entries.length > maxAncestors) return []

  const seen = new Set([currentId.toLowerCase()])
  const trail: string[] = []
  for (const entry of entries) {
    if (!entry || !flowIdPattern.test(entry)) return []
    const id = entry.toLowerCase()
    if (seen.has(id)) return []
    seen.add(id)
    trail.push(id)
  }
  return trail
}

export function flowEditorLocation(id: string, trail: readonly string[]): RouteLocationRaw {
  const index = trail.findIndex((ancestor) => ancestor.toLowerCase() === id.toLowerCase())
  // A circular call links back to the existing crumb.
  const via = (index === -1 ? trail : trail.slice(0, index)).slice(-maxAncestors)
  return { name: 'flow', params: { id }, query: via.length ? { via } : {} }
}
