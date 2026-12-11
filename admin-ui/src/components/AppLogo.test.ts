import { create } from '@bufbuild/protobuf'
import { mount } from '@vue/test-utils'
import { createPinia, disposePinia } from 'pinia'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { nextTick } from 'vue'

import icon from '@/assets/brand/wormation-icon.svg?no-inline'
import darkClaim from '@/assets/brand/wormation-logo-dark-claim.svg?no-inline'
import dark from '@/assets/brand/wormation-logo-dark.svg?no-inline'
import lightClaim from '@/assets/brand/wormation-logo-light-claim.svg?no-inline'
import light from '@/assets/brand/wormation-logo-light.svg?no-inline'
import { InstanceLogoSchema } from '@/gen/wormation/v1/system_pb'
import { useAppearanceStore } from '@/stores/appearance'

import AppLogo from './AppLogo.vue'

describe('AppLogo', () => {
  let pinia: ReturnType<typeof createPinia>

  beforeEach(() => {
    vi.stubGlobal('matchMedia', () => ({
      matches: false,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    }))
    pinia = createPinia()
  })

  afterEach(() => {
    disposePinia(pinia)
    vi.unstubAllGlobals()
  })

  it.each([
    { variant: 'full', sources: [light, dark], width: '183', alt: 'Wormation' },
    { variant: 'claim', sources: [lightClaim, darkClaim], width: '69', alt: 'Wormation — Low-code AI automation · Built with Rust' },
  ] as const)('renders both schemes for the $variant variant at its own aspect ratio', ({ variant, sources, width, alt }) => {
    const wrapper = mount(AppLogo, { props: { variant, height: 40 }, global: { plugins: [pinia] } })
    const images = wrapper.findAll('img')
    expect(images.map((image) => image.attributes('src'))).toEqual(sources)
    expect(images.map((image) => image.attributes('alt'))).toEqual([alt, alt])
    expect(images.map((image) => image.attributes('height'))).toEqual(['40', '40'])
    expect(images.map((image) => image.attributes('width'))).toEqual([width, width])
    expect(images.map((image) => image.classes())).toEqual([
      ['dark:hidden'],
      ['hidden', 'dark:block'],
    ])
  })

  it('renders the toolbar symbol at its natural aspect ratio', () => {
    const wrapper = mount(AppLogo, { props: { variant: 'icon' }, global: { plugins: [pinia] } })
    expect(wrapper.findAll('img')).toHaveLength(1)
    expect(wrapper.get('img').attributes()).toMatchObject({
      src: icon,
      alt: 'Wormation',
      height: '36',
      width: '93',
    })
  })

  it('uses the instance logo until it is reset', async () => {
    const appearance = useAppearanceStore(pinia)
    const wrapper = mount(AppLogo, { props: { variant: 'claim' }, global: { plugins: [pinia] } })
    appearance.setLogo(create(InstanceLogoSchema, {
      mimeType: 'image/png',
      data: new Uint8Array([0x89, 0x50, 0x4e, 0x47]),
    }))
    await nextTick()
    expect(wrapper.findAll('img')).toHaveLength(1)
    expect(wrapper.get('img').attributes('src')).toBe('data:image/png;base64,iVBORw==')
    expect(wrapper.get('img').attributes('height')).toBe('40')

    appearance.setLogo(undefined)
    await nextTick()
    const images = wrapper.findAll('img')
    expect(images.map((image) => image.attributes('src'))).toEqual([lightClaim, darkClaim])
    expect(images.map((image) => image.attributes('height'))).toEqual(['144', '144'])
  })
})
