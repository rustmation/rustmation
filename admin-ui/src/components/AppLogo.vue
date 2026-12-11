<script setup lang="ts">
import icon from '@/assets/brand/rustmation-icon.svg?no-inline'
import darkClaim from '@/assets/brand/rustmation-logo-dark-claim.svg?no-inline'
import dark from '@/assets/brand/rustmation-logo-dark.svg?no-inline'
import lightClaim from '@/assets/brand/rustmation-logo-light-claim.svg?no-inline'
import light from '@/assets/brand/rustmation-logo-light.svg?no-inline'

withDefaults(defineProps<{
  variant: 'full' | 'icon' | 'claim'
  height?: number
}>(), { height: 24 })
</script>

<template>
  <img
    v-if="variant === 'icon'"
    :src="icon"
    :width="height"
    :height="height"
    alt="Rustmation"
  >
  <template v-else>
    <img
      :src="variant === 'claim' ? lightClaim : light"
      :width="Math.round(height * 569 / 128)"
      :height="height"
      class="dark:hidden"
      alt="Rustmation"
    >
    <img
      :src="variant === 'claim' ? darkClaim : dark"
      :width="Math.round(height * 569 / 128)"
      :height="height"
      class="hidden dark:block"
      alt="Rustmation"
    >
  </template>
</template>
