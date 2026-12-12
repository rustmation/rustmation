import { describe, expect, it } from 'vitest'

import { MAX_INPUT_FIELDS, MAX_TEXT_LENGTH, readInputSchema, writeInputSchema } from './subflowInputSchema'

describe('Sub-flow input fields', () => {
  it('reads legacy JSON strings and objects without losing descriptions or text limits', () => {
    const schema = {
      properties: {
        orderId: { type: 'integer', description: 'Order reference' },
        note: { type: 'string', maxLength: 0 },
      },
      required: ['orderId'],
    }
    const result = readInputSchema(schema)
    expect(result).toEqual({ fields: [
      { name: 'orderId', type: 'integer', required: true, description: 'Order reference' },
      { name: 'note', type: 'string', required: false, description: '', maxLength: 0 },
    ] })
    expect(readInputSchema(JSON.stringify(schema))).toEqual(result)
    if ('fields' in result) {
      const generated = JSON.stringify(writeInputSchema(result.fields))
      expect(JSON.parse(generated)).toEqual({ type: 'object', ...schema })
      expect(readInputSchema(generated)).toEqual(result)
    }
  })

  it.each([undefined, '', '  ', {}, { type: 'object' }])('accepts empty input definitions (%j)', (value) => {
    expect(readInputSchema(value)).toEqual({ fields: [] })
  })

  it.each([
    '{',
    null,
    { type: 'array' },
    { required: ['missing'] },
    { properties: { ' ': { type: 'string' } } },
    { properties: { email: { type: 'string', format: 'email' } } },
    { properties: { note: { type: 'string', maxLength: MAX_TEXT_LENGTH + 1 } } },
    { properties: { id: { type: 'integer', maxLength: 5 } } },
    { properties: Object.fromEntries(Array.from({ length: MAX_INPUT_FIELDS + 1 }, (_, index) => [index, { type: 'string' }])) },
  ])('reports incompatible input definitions (%j)', (value) => {
    expect(readInputSchema(value)).toHaveProperty('error')
  })

  it('preserves exact keys, including names shared with JavaScript object members', () => {
    const result = readInputSchema('{"properties":{"__proto__":{"type":"object"},"constructor":{"type":"string"}},"required":["__proto__"]}')
    expect(result).toHaveProperty('fields')
    if ('fields' in result) {
      const schema = writeInputSchema(result.fields)
      expect(Object.keys(schema.properties)).toEqual(['__proto__', 'constructor'])
      expect(readInputSchema(JSON.stringify(schema))).toEqual(result)
    }
  })
})
