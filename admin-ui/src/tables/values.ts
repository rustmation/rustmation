import { InternalColumnKind as Kind, InternalFilterOperator as Op } from '@/gen/wormation/v1/table_pb'

export { Kind, Op }

export const kindLabels: Record<Kind, string> = {
  [Kind.UNSPECIFIED]: 'Unknown',
  [Kind.VARCHAR]: 'Short text',
  [Kind.TEXT]: 'Long text',
  [Kind.INT]: 'Whole number',
  [Kind.BIGINT]: 'Large whole number',
  [Kind.FLOAT]: 'Decimal number',
  [Kind.BOOLEAN]: 'Yes / No',
  [Kind.JSON]: 'JSON',
  [Kind.DATE]: 'Date',
  [Kind.DATETIME]: 'Date and time',
  [Kind.TIMESTAMP]: 'Date and time with time zone',
  [Kind.TIME]: 'Time',
  [Kind.MONEY]: 'Money',
  [Kind.LINK]: 'Link to table',
}

const ordered = new Set([Kind.INT, Kind.BIGINT, Kind.FLOAT, Kind.DATE, Kind.DATETIME, Kind.TIMESTAMP, Kind.TIME, Kind.MONEY])

export function isText(kind: Kind | undefined) {
  return kind === Kind.TEXT || kind === Kind.VARCHAR
}

export function isNumeric(kind: Kind | undefined) {
  return kind === Kind.INT || kind === Kind.BIGINT || kind === Kind.FLOAT || kind === Kind.MONEY
}

export function tableFilterOptions(kind: Kind) {
  const temporal = [Kind.DATE, Kind.DATETIME, Kind.TIMESTAMP, Kind.TIME].includes(kind)
  const options = [
    { value: String(Op.EMPTY), label: 'Is empty' },
    { value: String(Op.NOT_EMPTY), label: 'Is not empty' },
  ]
  if (kind === Kind.BOOLEAN) {
    options.push(
      { value: String(Op.IS_TRUE), label: 'Is true' },
      { value: String(Op.IS_FALSE), label: 'Is false' },
      { value: String(Op.EQUAL), label: 'Equals' },
    )
  } else {
    options.push({ value: String(Op.EQUAL), label: kind === Kind.DATE ? 'On' : 'Equals' })
  }
  if (isText(kind)) {
    options.push(
      { value: String(Op.CONTAINS), label: 'Contains' },
      { value: String(Op.STARTS_WITH), label: 'Starts with' },
      { value: String(Op.ENDS_WITH), label: 'Ends with' },
    )
  }
  if (ordered.has(kind)) {
    options.push(
      { value: String(Op.LESS), label: temporal ? 'Before' : 'Less than' },
      { value: String(Op.GREATER), label: temporal ? 'After' : 'Greater than' },
      { value: String(Op.RANGE), label: 'Inclusive range' },
    )
  }
  return options
}

export function filterTakesValue(operator: number) {
  return [Op.EQUAL, Op.CONTAINS, Op.LESS, Op.GREATER, Op.RANGE, Op.STARTS_WITH, Op.ENDS_WITH].includes(operator)
}

export function controlValue(encoded: string | undefined, kind: Kind): string {
  if (encoded === undefined) return ''
  if (kind === Kind.JSON) return encoded
  const value: unknown = JSON.parse(encoded)
  return typeof value === 'string' || typeof value === 'boolean' || typeof value === 'number' ? String(value) : encoded
}

export function encodeValue(value: string, kind: Kind): string {
  if (kind === Kind.JSON) {
    // Validate syntax while preserving the original numeric lexemes.
    JSON.parse(value)
    return value
  }
  if (kind === Kind.INT || kind === Kind.FLOAT) {
    const number = Number(value)
    if (!value.trim() || !Number.isFinite(number) || (kind === Kind.INT && !Number.isInteger(number))) {
      throw new Error(kind === Kind.INT ? 'Enter a whole number.' : 'Enter a finite number.')
    }
    return JSON.stringify(number)
  }
  if (kind === Kind.BOOLEAN) return value === 'true' ? 'true' : 'false'
  if (kind === Kind.DATETIME && value.length === 16) return JSON.stringify(`${value}:00`)
  return JSON.stringify(value)
}
