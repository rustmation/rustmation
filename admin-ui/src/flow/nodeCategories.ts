// Palette category order, accent colours and rail icons.
import { Box, Database, GitFork, Globe, Plug, Sparkles, Wrench, Zap } from '@lucide/vue'
import type { Component } from 'vue'

type CategoryStyle = { accent: string; icon: Component }

/** Fixed order; other categories (e.g. plugins) follow alphabetically. */
const KNOWN: [string, CategoryStyle][] = [
  ['Triggers', { accent: 'var(--node-cat-trigger)', icon: Zap }],
  ['AI', { accent: 'var(--node-cat-ai)', icon: Sparkles }],
  ['Flow', { accent: 'var(--node-cat-flow)', icon: GitFork }],
  ['Data', { accent: 'var(--node-cat-data)', icon: Database }],
  ['Network', { accent: 'var(--node-cat-network)', icon: Globe }],
  ['Integrations', { accent: 'var(--node-cat-integration)', icon: Plug }],
  ['Utility', { accent: 'var(--node-cat-utility)', icon: Wrench }],
]
const STYLES = new Map(KNOWN)
const RANK = new Map(KNOWN.map(([name], i) => [name, i]))

export function compareCategories(a: string, b: string): number {
  const ra = RANK.get(a) ?? KNOWN.length
  const rb = RANK.get(b) ?? KNOWN.length
  return ra - rb || a.localeCompare(b)
}

export function categoryStyle(category: string): CategoryStyle {
  return STYLES.get(category) ?? { accent: 'var(--node-cat-other)', icon: Box }
}
