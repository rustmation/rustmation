<script setup lang="ts">
import { computed, ref } from 'vue'

import icon from '@/assets/brand/wormation-icon.svg?no-inline'
import darkClaim from '@/assets/brand/wormation-logo-dark-claim.svg?no-inline'
import dark from '@/assets/brand/wormation-logo-dark.svg?no-inline'
import lightClaim from '@/assets/brand/wormation-logo-light-claim.svg?no-inline'
import light from '@/assets/brand/wormation-logo-light.svg?no-inline'
import { useAppearanceStore } from '@/stores/appearance'

const props = defineProps<{
  variant: 'full' | 'icon' | 'claim'
  height?: number
}>()

const logoLayouts = {
  full: { aspectRatio: 1100 / 240, defaultHeight: 24 },
  icon: { aspectRatio: 900 / 350, defaultHeight: 36 },
  claim: { aspectRatio: 900 / 520, defaultHeight: 144 },
}

const appearance = useAppearanceStore()
const failedLogo = ref<string>()
const logoHeight = computed(() => props.height ?? logoLayouts[props.variant].defaultHeight)
const logoWidth = computed(() => Math.round(logoHeight.value * logoLayouts[props.variant].aspectRatio))
const logoAlt = computed(() => props.variant === 'claim' ? 'Wormation — Low-code AI automation · Built with Rust' : 'Wormation')
const instanceHeight = computed(() => props.height ?? (props.variant === 'claim' ? 40 : 24))
</script>

<template>
  <img
    v-if="appearance.logoSrc && appearance.logoSrc !== failedLogo"
    :key="appearance.logoSrc"
    :src="appearance.logoSrc"
    :height="instanceHeight"
    :style="{
      '--instance-logo-width': `${Math.round(instanceHeight * 569 / 128)}px`,
      '--instance-logo-mobile-width': `${Math.round(instanceHeight * (variant === 'icon' ? 2.5 : 569 / 128))}px`,
    }"
    class="block w-auto max-w-(--instance-logo-mobile-width) object-contain md:max-w-(--instance-logo-width)"
    alt="Wormation"
    @error="failedLogo = appearance.logoSrc"
  >
  <img
    v-else-if="variant === 'icon'"
    :src="icon"
    :width="logoWidth"
    :height="logoHeight"
    alt="Wormation"
  >
  <template v-else>
    <img
      :src="variant === 'claim' ? lightClaim : light"
      :width="logoWidth"
      :height="logoHeight"
      class="dark:hidden"
      :alt="logoAlt"
    >
    <img
      :src="variant === 'claim' ? darkClaim : dark"
      :width="logoWidth"
      :height="logoHeight"
      class="hidden dark:block"
      :alt="logoAlt"
    >
  </template>
</template>
