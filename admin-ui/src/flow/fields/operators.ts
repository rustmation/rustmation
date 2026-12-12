// Condition operators understood by wormation-expr (camelCase names).
export const OPERATORS = [
  { value: 'equals', label: 'is equal to' },
  { value: 'notEquals', label: 'is not equal to' },
  { value: 'contains', label: 'contains' },
  { value: 'notContains', label: 'does not contain' },
  { value: 'startsWith', label: 'starts with' },
  { value: 'endsWith', label: 'ends with' },
  { value: 'regex', label: 'matches regex' },
  { value: 'gt', label: '>' },
  { value: 'gte', label: '≥' },
  { value: 'lt', label: '<' },
  { value: 'lte', label: '≤' },
  { value: 'isEmpty', label: 'is empty', unary: true },
  { value: 'isNotEmpty', label: 'is not empty', unary: true },
  { value: 'isTrue', label: 'is true', unary: true },
  { value: 'isFalse', label: 'is false', unary: true },
  { value: 'exists', label: 'exists', unary: true },
  { value: 'notExists', label: 'does not exist', unary: true },
]

export function isUnary(op: string): boolean {
  return OPERATORS.some((o) => o.value === op && o.unary)
}

export type Condition = { left: string; operator: string; right: string }
export type ConditionGroup = { combinator?: 'and' | 'or'; conditions?: (Condition | ConditionGroup)[] }

export function newCondition(): Condition {
  return { left: '{{ $json. }}', operator: 'equals', right: '' }
}
