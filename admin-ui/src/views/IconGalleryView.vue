<script setup lang="ts">
// Dev-only review page for node icons (/dev/icons): every built-in node icon and brand glyph
// at the sizes the editor uses, in the light and the dark theme.
import NodeIcon from '@/components/NodeIcon.vue'
import { BRAND_ICONS } from '@/lib/brand-icons'
import { findNodeIcon } from '@/lib/icons'
import manifest from '@/lib/node-icons.json'
import { categoryStyle } from '@/flow/nodeCategories'
import GuideLink from '@/help/GuideLink.vue'
import { useAuthStore } from '@/stores/auth'

const auth = useAuthStore()
const SIZES = [16, 24, 32]
const themes = ['light', 'dark'] as const
const brands = Object.keys(BRAND_ICONS).map((name) => `brand:${name}`)
const nodes = [...manifest].sort((a, b) => a.category.localeCompare(b.category) || a.kind.localeCompare(b.kind))
</script>

<template>
  <main class="grid gap-6 p-6 lg:grid-cols-2">
    <header
      v-if="!auth.loggedIn"
      class="flex items-center justify-between lg:col-span-2"
    >
      <h1 class="text-xl font-semibold">
        Icon gallery
      </h1>
      <GuideLink />
    </header>
    <section
      v-for="theme in themes"
      :key="theme"
      :class="theme"
      class="rounded-xl border bg-background p-4 text-foreground"
    >
      <h2 class="mb-3 text-sm font-semibold">
        Brand glyphs · {{ theme }}
      </h2>
      <div class="mb-6 grid grid-cols-[repeat(auto-fill,minmax(7rem,1fr))] gap-3">
        <figure
          v-for="icon in brands"
          :key="icon"
          class="flex flex-col items-center gap-2 rounded-lg border bg-card p-3"
        >
          <div class="flex items-end gap-3">
            <NodeIcon
              v-for="size in SIZES"
              :key="size"
              :name="icon"
              :style="{ width: `${size}px`, height: `${size}px` }"
            />
          </div>
          <figcaption class="text-xs text-muted-foreground">
            {{ icon }}
          </figcaption>
        </figure>
      </div>

      <h2 class="mb-3 text-sm font-semibold">
        Node types · {{ theme }}
      </h2>
      <div class="grid grid-cols-[repeat(auto-fill,minmax(10rem,1fr))] gap-2">
        <div
          v-for="node in nodes"
          :key="node.kind"
          class="flex items-center gap-3 rounded-lg border bg-card p-2"
          :class="{ 'border-destructive': !findNodeIcon(node.icon) }"
        >
          <NodeIcon
            :name="node.icon"
            class="size-8 shrink-0"
            :stroke-width="1.75"
            :style="{ color: categoryStyle(node.category).accent }"
          />
          <div class="min-w-0 text-xs">
            <div class="truncate font-medium">
              {{ node.kind }}
            </div>
            <div class="truncate text-muted-foreground">
              {{ node.icon }}
            </div>
          </div>
        </div>
      </div>
    </section>
  </main>
</template>
