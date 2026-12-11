<script setup lang="ts">
import { ref } from 'vue'

import icon from '@/assets/brand/wormation-icon.svg?no-inline'
import darkClaim from '@/assets/brand/wormation-logo-dark-claim.svg?no-inline'
import dark from '@/assets/brand/wormation-logo-dark.svg?no-inline'
import lightClaim from '@/assets/brand/wormation-logo-light-claim.svg?no-inline'
import light from '@/assets/brand/wormation-logo-light.svg?no-inline'
import { useAppearanceStore } from '@/stores/appearance'

withDefaults(defineProps<{
  variant: 'full' | 'icon' | 'claim'
  height?: number
}>(), { height: 24 })

const appearance = useAppearanceStore()
const failedLogo = ref<string>()
</script>

<template>
  <img
    v-if="appearance.logoSrc && appearance.logoSrc !== failedLogo"
    :key="appearance.logoSrc"
    :src="appearance.logoSrc"
    :height="height"
    :style="{ maxWidth: `${Math.round(height * (variant === 'icon' ? 2.5 : 569 / 128))}px` }"
    class="block w-auto object-contain"
    alt="Wormation"
    @error="failedLogo = appearance.logoSrc"
  >
  <img
    v-else-if="variant === 'icon'"
    :src="icon"
    :width="height"
    :height="height"
    alt="Wormation"
  >
  <template v-else>
    <img
      :src="variant === 'claim' ? lightClaim : light"
      :width="Math.round(height * 569 / 128)"
      :height="height"
      class="dark:hidden"
      alt="Wormation"
    >
    <img
      :src="variant === 'claim' ? darkClaim : dark"
      :width="Math.round(height * 569 / 128)"
      :height="height"
      class="hidden dark:block"
      alt="Wormation"
    >
  </template>
</template>
