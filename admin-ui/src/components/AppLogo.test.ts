import { create } from '@bufbuild/protobuf'
import { mount } from '@vue/test-utils'
import { createPinia, disposePinia } from 'pinia'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { nextTick } from 'vue'

import icon from '@/assets/brand/rustmation-icon.svg?no-inline'
import darkClaim from '@/assets/brand/rustmation-logo-dark-claim.svg?no-inline'
import dark from '@/assets/brand/rustmation-logo-dark.svg?no-inline'
import lightClaim from '@/assets/brand/rustmation-logo-light-claim.svg?no-inline'
import light from '@/assets/brand/rustmation-logo-light.svg?no-inline'
import { InstanceLogoSchema } from '@/gen/rustmation/v1/system_pb'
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
    { variant: 'full', sources: [light, dark] },
    { variant: 'claim', sources: [lightClaim, darkClaim] },
  ] as const)('renders both schemes for the $variant variant', ({ variant, sources }) => {
    const wrapper = mount(AppLogo, { props: { variant, height: 40 }, global: { plugins: [pinia] } })
    const images = wrapper.findAll('img')
    expect(images.map((image) => image.attributes('src'))).toEqual(sources)
    expect(images.map((image) => image.attributes('alt'))).toEqual(['Rustmation', 'Rustmation'])
    expect(images.map((image) => image.attributes('height'))).toEqual(['40', '40'])
    expect(images.map((image) => image.classes())).toEqual([
      ['dark:hidden'],
      ['hidden', 'dark:block'],
    ])
  })

  it('uses the same icon for both schemes and defaults to 24px', () => {
    const wrapper = mount(AppLogo, { props: { variant: 'icon' }, global: { plugins: [pinia] } })
    expect(wrapper.findAll('img')).toHaveLength(1)
    expect(wrapper.get('img').attributes()).toMatchObject({
      src: icon,
      alt: 'Rustmation',
      height: '24',
      width: '24',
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

    appearance.setLogo(undefined)
    await nextTick()
    expect(wrapper.findAll('img').map((image) => image.attributes('src'))).toEqual([lightClaim, darkClaim])
  })
})
