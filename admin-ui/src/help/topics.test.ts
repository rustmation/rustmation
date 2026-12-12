import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

import { describe, expect, it } from 'vitest'

import { router } from '@/router'

import { guideDestination, guideHref, guideIsPublic, isGuideTopicId, topics, type GuideArticle } from './topics'

const screenshots = resolve(dirname(fileURLToPath(import.meta.url)), '../../public/help-screenshots')

describe('User Guide coverage', () => {
  it('maps every rendered product route to its own bundled article', async () => {
    const routes = router.getRoutes().filter(({ components, name }) => components && name !== 'guide')
    const mappedTopics = new Set<string>()
    for (const route of routes) {
      const { help } = route.meta
      expect(help, `${route.path} needs a contextual Help link`).toBeDefined()
      if (!help) continue
      expect(mappedTopics.has(help), `${route.path} shares a Help article with another page`).toBe(false)
      mappedTopics.add(help)
      expect(topics[help].title).toBe(route.meta.title)
      expect(router.resolve(guideHref({ topic: help })).name).toBe('guide')
      expect((await topics[help].load()).default.sections.length).toBeGreaterThan(0)
    }
    expect(mappedTopics.has('dev-icons')).toBe(import.meta.env.DEV)
  })

  it('resolves unique article links and authored section anchors', async () => {
    const urls = new Set<string>()
    for (const topic in topics) {
      if (!isGuideTopicId(topic) || (topic === 'dev-icons' && !import.meta.env.DEV)) continue
      const href = guideHref({ topic })
      expect(urls.has(href)).toBe(false)
      urls.add(href)
      const route = router.resolve(href)
      expect(guideDestination(route.params.topic, route.hash)?.topic).toBe(topic)

      const article: GuideArticle = (await topics[topic].load()).default
      const anchors = article.sections.flatMap(({ id }) => id ? [id] : [])
      expect(new Set(anchors).size).toBe(anchors.length)
      for (const section of anchors) {
        expect(section).toMatch(/^[a-z0-9]+(?:-[a-z0-9]+)*$/)
        const linked = router.resolve(guideHref({ topic, section }))
        expect(guideDestination(linked.params.topic, linked.hash)).toEqual({ topic, section })
      }
      for (const { file, width, height, alt, caption } of article.sections.flatMap(({ figures }) => figures ?? [])) {
        expect(alt.trim()).not.toBe('')
        expect(caption.trim()).not.toBe('')
        const png = await readFile(resolve(screenshots, file))
        expect(png.toString('ascii', 12, 16)).toBe('IHDR')
        expect([png.readUInt32BE(16), png.readUInt32BE(20)], file).toEqual([width, height])
      }
    }
    expect((await topics.library.load()).default.sections).toEqual(expect.arrayContaining([
      expect.objectContaining({ id: 'drafts' }),
    ]))
  })

  it('keeps pre-authentication help public and resolves unknown slugs safely', () => {
    expect(guideIsPublic({ topic: 'home' })).toBe(true)
    expect(guideIsPublic({ topic: 'login' })).toBe(true)
    expect(guideIsPublic({ topic: 'invite' })).toBe(true)
    expect(guideIsPublic({ topic: 'flow' })).toBe(false)
    expect(guideDestination(['flows', 'missing'], '')).toBeUndefined()
    expect(guideDestination('__proto__', '')).toBeUndefined()
  })
})
