import { mount } from '@vue/test-utils'
import { describe, expect, it } from 'vitest'

import icon from '@/assets/brand/rustmation-icon.svg?no-inline'
import darkClaim from '@/assets/brand/rustmation-logo-dark-claim.svg?no-inline'
import dark from '@/assets/brand/rustmation-logo-dark.svg?no-inline'
import lightClaim from '@/assets/brand/rustmation-logo-light-claim.svg?no-inline'
import light from '@/assets/brand/rustmation-logo-light.svg?no-inline'

import AppLogo from './AppLogo.vue'

describe('AppLogo', () => {
  it.each([
    { variant: 'full', sources: [light, dark] },
    { variant: 'claim', sources: [lightClaim, darkClaim] },
  ] as const)('renders both schemes for the $variant variant', ({ variant, sources }) => {
    const wrapper = mount(AppLogo, { props: { variant, height: 40 } })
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
    const wrapper = mount(AppLogo, { props: { variant: 'icon' } })
    expect(wrapper.findAll('img')).toHaveLength(1)
    expect(wrapper.get('img').attributes()).toMatchObject({
      src: icon,
      alt: 'Rustmation',
      height: '24',
      width: '24',
    })
  })
})
