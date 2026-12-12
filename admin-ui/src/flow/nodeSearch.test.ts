import { create } from '@bufbuild/protobuf'
import { describe, expect, it } from 'vitest'

import { NodeTypeSchema } from '@/gen/wormation/v1/flow_pb'

import { type PortNeed, canProvide, groupByCategory, highlightParts, normalize, searchNodeTypes } from './nodeSearch'
import { pushRecent } from './recentNodes'

const t = (type: string, displayName: string, category: string, extra: Partial<{ description: string; trigger: boolean; inputs: string[]; outputs: string[] }> = {}) =>
  create(NodeTypeSchema, { type, displayName, category, inputs: ['main'], outputs: ['main'], ...extra })

const types = [
  t('trigger.webhook', 'Webhook', 'Triggers', { trigger: true, inputs: [], description: 'Start on an HTTP request' }),
  t('core.http', 'HTTP Request', 'Network', { description: 'Call an HTTP API' }),
  t('core.set', 'Edit Fields', 'Data', { description: 'Set item fields' }),
  t('core.merge', 'Merge', 'Flow', { inputs: ['input1', 'input2'] }),
  t('ai.agent', 'AI Agent', 'AI', { description: 'Agent with tools' }),
  t('plugin.resume', 'Résumé Parser', 'Acme Plugins'),
  t('core.note', 'Sticky Note', 'Utility', { inputs: [], outputs: [] }),
]
const names = (query: string, need?: PortNeed) => searchNodeTypes(types, query, need).map((m) => m.type.type)

describe('node search', () => {
  it('ranks name prefixes above word, ID and description matches', () => {
    expect(names('http')[0]).toBe('core.http')
    expect(names('http')).toContain('trigger.webhook') // description only
    expect(names('re')[0]).toBe('plugin.resume') // name prefix beats "HTTP Request" word match
    expect(names('re').indexOf('core.http')).toBeLessThan(names('re').indexOf('trigger.webhook'))
  })

  it('matches all tokens in any order, ignoring case and diacritics', () => {
    expect(names('req HTTP')).toEqual(['core.http', 'trigger.webhook']) // webhook via its description
    expect(names('resume')).toEqual(['plugin.resume'])
    expect(names('http zebra')).toEqual([])
    expect(normalize('Résumé').text).toBe('resume')
  })

  it('finds Format Parser by format while keeping legacy parser IDs out of the picker', () => {
    const parser = t('core.parseDocument', 'Format Parser', 'Data', {
      description: 'Parse JSON, YAML, XML, HTML, or CSS text into a JSON value.',
    })
    const legacy = t('core.parseXml', 'Parse XML', 'Data')
    legacy.configSchemaJson = JSON.stringify({ hiddenFromPicker: true })
    for (const format of ['json', 'yaml', 'xml', 'html', 'css']) {
      expect(searchNodeTypes([legacy, parser], `parse ${format}`).map((match) => match.type.type))
        .toEqual(['core.parseDocument'])
    }
    expect(canProvide(legacy, undefined)).toBe(false)
  })

  it('returns highlight ranges in the original name', () => {
    const [match] = searchNodeTypes(types, 'resu')
    expect(match?.ranges).toEqual([[0, 4]])
    expect(highlightParts('Résumé Parser', match!.ranges)).toEqual([
      { text: 'Résu', match: true },
      { text: 'mé Parser', match: false },
    ])
    const [http] = searchNodeTypes(types, 'request http')
    expect(http?.ranges).toEqual([[0, 4], [5, 12]])
  })

  it('filters by the port the new node must offer', () => {
    expect(names('', 'input')).not.toContain('trigger.webhook')
    expect(names('', 'input')).not.toContain('core.note')
    expect(names('', 'input')).toContain('core.merge')
    expect(names('', 'output')).toContain('trigger.webhook')
    expect(names('', 'output')).not.toContain('core.note')
    expect(canProvide(types[0]!, undefined)).toBe(true)
  })

  it('requires both an input and a normal output when inserting on a connection', () => {
    expect(names('', 'both')).toEqual(expect.arrayContaining(['core.merge', 'core.set']))
    expect(names('webhook', 'both')).toEqual([])
    expect(names('', 'both')).not.toContain('core.note')
    const sink = t('test.sink', 'Sink', 'Data', { outputs: [] })
    expect(canProvide(sink, 'input')).toBe(true)
    expect(canProvide(sink, 'both')).toBe(false)
  })

  it('groups by category in palette order with plugins last', () => {
    expect(groupByCategory(searchNodeTypes(types, '')).map((g) => g.category))
      .toEqual(['Triggers', 'AI', 'Flow', 'Data', 'Network', 'Utility', 'Acme Plugins'])
  })
})

describe('recent node types', () => {
  it('moves a type to the front and caps the list', () => {
    expect(pushRecent(['a', 'b', 'c'], 'b')).toEqual(['b', 'a', 'c'])
    expect(pushRecent(['a', 'b', 'c'], 'd', 3)).toEqual(['d', 'a', 'b'])
  })
})
