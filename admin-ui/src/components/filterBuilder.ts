export type FilterCombinator = 'and' | 'or'

export interface FilterCondition {
  id: string
  kind: 'condition'
  field?: string
  operator?: string
  operands?: unknown
}

export interface FilterGroup {
  id: string
  kind: 'group'
  combinator: FilterCombinator
  children: (FilterCondition | FilterGroup)[]
}

export interface FilterLimits {
  conditions: number
  groups: number
  depth: number
}

export interface FilterOperandsSlot {
  condition: FilterCondition
  label: string
  update: (operands: unknown) => void
}

export function isFilterRecord(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === 'object' && !Array.isArray(value)
}

export function countFilters(group: FilterGroup): Omit<FilterLimits, 'depth'> {
  let groups = 1
  let conditions = 0
  for (const child of group.children) {
    if (child.kind === 'condition') {
      conditions++
    } else {
      const count = countFilters(child)
      groups += count.groups
      conditions += count.conditions
    }
  }
  return { groups, conditions }
}
