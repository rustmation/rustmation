import { create, equals } from '@bufbuild/protobuf'

import type { FilterCondition, FilterGroup } from '@/components/filterBuilder'
import { isFilterRecord } from '@/components/filterBuilder'
import {
  InternalFilterCombinator as Combinator,
  InternalRowFilterClauseSchema,
  InternalRowFilterGroupSchema,
  InternalRowFilterSchema,
  type InternalColumnSpec,
  type InternalRowFilter,
  type InternalRowFilterClause,
  type InternalRowFilterGroup,
  type InternalTableView,
} from '@/gen/wormation/v1/table_pb'
import { controlValue, encodeValue, filterTakesValue, Kind, Op, tableFilterOptions } from '@/tables/values'

export type GridFilters = { kind: 'flat'; filters: InternalRowFilter[] } | { kind: 'group'; group: InternalRowFilterGroup }
export const noGridFilters: GridFilters = { kind: 'flat', filters: [] }

export function viewFilters(view: InternalTableView): GridFilters {
  return view.filterGroup ? { kind: 'group', group: view.filterGroup } : { kind: 'flat', filters: view.filters }
}

export function gridFilterLeaves(filters: GridFilters): InternalRowFilter[] {
  if (filters.kind === 'flat') return filters.filters
  return filters.group.children.flatMap(({ clause }) => {
    if (clause.case === 'condition') return [clause.value]
    return clause.case === 'group' ? gridFilterLeaves({ kind: 'group', group: clause.value }) : []
  })
}

export function sameGridFilters(left: GridFilters, right: GridFilters) {
  if (left.kind === 'group') return right.kind === 'group' && equals(InternalRowFilterGroupSchema, left.group, right.group)
  return right.kind === 'flat' && left.filters.length === right.filters.length
    && left.filters.every((filter) => right.filters.some((other) => equals(InternalRowFilterSchema, filter, other)))
}

export function gridFilterOperands(condition: FilterCondition) {
  const operands = isFilterRecord(condition.operands) ? condition.operands : {}
  return {
    value: typeof operands.value === 'string' ? operands.value : undefined,
    upper: typeof operands.upper === 'string' ? operands.upper : undefined,
  }
}

export function readGridFilters(filters: GridFilters, specs: ReadonlyMap<string, InternalColumnSpec>, id = 'filters'): FilterGroup {
  const group: FilterGroup = { kind: 'group', id, combinator: 'and', children: [] }
  if (filters.kind === 'group' && filters.group.combinator === Combinator.OR) group.combinator = 'or'
  function readCondition(filter: InternalRowFilter, id: string): FilterCondition {
    const spec = specs.get(filter.columnId)
    return {
      kind: 'condition', id, field: filter.columnId, operator: String(filter.operator),
      operands: {
        value: filter.valueJson && spec ? controlValue(filter.valueJson, spec.kind) : undefined,
        upper: filter.upperJson && spec ? controlValue(filter.upperJson, spec.kind) : undefined,
      },
    }
  }
  group.children = filters.kind === 'flat'
    ? filters.filters.map((filter, index) => readCondition(filter, `${id}-${index}`))
    : filters.group.children.flatMap(({ clause }, index): FilterGroup['children'] => {
      const childId = `${id}-${index}`
      if (clause.case === 'condition') return [readCondition(clause.value, childId)]
      return clause.case === 'group' ? [readGridFilters({ kind: 'group', group: clause.value }, specs, childId)] : []
    })
  return group
}

export function writeGridFilters(tree: FilterGroup, specs: ReadonlyMap<string, InternalColumnSpec>): GridFilters {
  if (!tree.children.length) return noGridFilters

  function writeCondition(condition: FilterCondition, path: string): InternalRowFilter {
    const spec = specs.get(condition.field ?? '')
    if (!condition.field || !spec) throw new Error(`Condition ${path}: choose an available column.`)
    const kind = spec.kind
    if (!tableFilterOptions(kind).some(({ value }) => value === condition.operator)) {
      throw new Error(`Condition ${path}: choose an operator for this column.`)
    }
    const operator = Number(condition.operator)
    const operands = gridFilterOperands(condition)
    function encode(input: string | undefined, label: string) {
      if (input === undefined || (kind === Kind.BOOLEAN && input === '')) {
        throw new Error(`Condition ${path}: enter ${label}.`)
      }
      try {
        return encodeValue(input, kind)
      } catch (failure) {
        throw new Error(`Condition ${path}: ${failure instanceof Error ? failure.message : 'Invalid value.'}`)
      }
    }
    return create(InternalRowFilterSchema, {
      columnId: condition.field,
      operator,
      valueJson: filterTakesValue(operator) ? encode(operands.value, 'a value') : '',
      upperJson: operator === Op.RANGE ? encode(operands.upper, 'the upper bound') : '',
    })
  }

  function writeGroup(group: FilterGroup, parent: string): InternalRowFilterGroup {
    if (!group.children.length) throw new Error(`Group ${parent}: add a condition or remove the empty group.`)
    return create(InternalRowFilterGroupSchema, {
      combinator: group.combinator === 'and' ? Combinator.AND : Combinator.OR,
      children: group.children.map((entry, index) => {
        const path = parent ? `${parent}.${index + 1}` : String(index + 1)
        const clause: InternalRowFilterClause['clause'] = entry.kind === 'group'
          ? { case: 'group', value: writeGroup(entry, path) }
          : { case: 'condition', value: writeCondition(entry, path) }
        return create(InternalRowFilterClauseSchema, { clause })
      }),
    })
  }

  const group = writeGroup(tree, '')
  if (tree.combinator === 'and') {
    const filters = group.children.flatMap(({ clause }) => clause.case === 'condition' ? [clause.value] : [])
    if (filters.length === group.children.length && new Set(filters.map(({ columnId }) => columnId)).size === filters.length) {
      return { kind: 'flat', filters }
    }
  }
  return { kind: 'group', group }
}
