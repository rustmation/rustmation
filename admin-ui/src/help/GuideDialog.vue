<script setup lang="ts">
import { BookOpen, ChevronDown, ExternalLink } from '@lucide/vue'
import { computed, nextTick, ref, shallowRef, useTemplateRef, watch } from 'vue'

import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogTitle } from '@/components/ui/dialog'

import GuideNavigation from './GuideNavigation.vue'
import { guideHref, topics, type GuideArticle, type GuideTopicId } from './topics'
import { useGuide } from './useGuide'

const { current, navigate, close, restoreFocus } = useGuide()
const contentsOpen = ref(false)
const active = computed(() => current.value?.destination)
const title = computed(() => active.value ? topics[active.value.topic].title : 'Article not found')
const panel = useTemplateRef<HTMLElement>('panel')
const heading = useTemplateRef<HTMLHeadingElement>('heading')
const article = shallowRef<GuideArticle>()
const failed = ref(false)
const retry = ref(0)
const section = computed(() => {
  const requested = active.value?.section
  return requested && article.value?.sections.some(({ id }) => id === requested) ? requested : undefined
})

watch([() => active.value?.topic, retry], async ([topic], _, onCleanup) => {
  article.value = undefined
  failed.value = false
  if (!topic) return
  let cancelled = false
  onCleanup(() => { cancelled = true })
  try {
    const loaded = await topics[topic].load()
    if (!cancelled) article.value = loaded.default
  } catch {
    if (!cancelled) failed.value = true
  }
}, { immediate: true })

function focusArticle() {
  const scrollPanel = panel.value
  if (!scrollPanel) return
  const anchor = section.value
    ? [...scrollPanel.querySelectorAll<HTMLElement>('[data-guide-section]')].find(({ id }) => id === section.value)
    : undefined
  scrollPanel.scrollTop = anchor
    ? scrollPanel.scrollTop + anchor.getBoundingClientRect().top - scrollPanel.getBoundingClientRect().top
    : 0
  const focusTarget = anchor ?? heading.value
  focusTarget?.focus({ preventScroll: true })
}

watch(current, async (selection) => {
  contentsOpen.value = false
  if (selection) {
    await nextTick()
    if (selection === current.value) focusArticle()
  }
})

watch(section, async (anchor) => {
  if (!anchor) return
  await nextTick()
  if (anchor === section.value && panel.value?.contains(document.activeElement)) focusArticle()
})

function select(topic: GuideTopicId) {
  navigate({ topic })
}

function openFocus(event: Event) {
  event.preventDefault()
  focusArticle()
}

function closeFocus(event: Event) {
  event.preventDefault()
  if (!current.value) restoreFocus()
}
</script>

<template>
  <Dialog
    :open="!!current"
    @update:open="!$event && close()"
  >
    <DialogContent
      class="flex h-[min(48rem,calc(100dvh-1.5rem))] w-[calc(100%-1.5rem)] max-w-5xl flex-col gap-0 overflow-hidden p-0 motion-reduce:animate-none sm:max-w-5xl"
      :aria-describedby="undefined"
      @open-auto-focus="openFocus"
      @close-auto-focus="closeFocus"
    >
      <header class="flex h-14 shrink-0 items-center gap-2 border-b px-4 pr-12 md:px-6">
        <BookOpen
          aria-hidden="true"
          class="size-4 text-primary-text"
        />
        <DialogTitle class="text-base">
          User Guide
        </DialogTitle>
      </header>
      <div class="flex min-h-0 flex-1 flex-col md:flex-row">
        <aside class="shrink-0 border-b bg-muted/25 md:w-56 md:overflow-y-auto md:border-r md:border-b-0">
          <Button
            variant="ghost"
            size="sm"
            class="m-2 md:hidden"
            aria-controls="guide-navigation"
            :aria-expanded="contentsOpen"
            @click="contentsOpen = !contentsOpen"
          >
            <ChevronDown
              aria-hidden="true"
              :class="{ 'rotate-180': contentsOpen }"
            />
            Guide contents
          </Button>
          <div :class="['max-h-[34dvh] overflow-y-auto md:block md:max-h-none md:overflow-visible', { hidden: !contentsOpen }]">
            <GuideNavigation
              :active="active?.topic"
              @select="select"
            />
          </div>
        </aside>
        <div
          ref="panel"
          class="min-h-0 min-w-0 flex-1 overflow-y-auto overscroll-contain"
        >
          <article class="mx-auto max-w-[48rem] space-y-6 p-4 text-sm leading-relaxed sm:p-7 md:p-8">
            <div class="space-y-2 border-b pb-5">
              <h2
                ref="heading"
                tabindex="-1"
                class="text-2xl font-semibold tracking-tight focus:outline-none"
              >
                {{ title }}
              </h2>
              <p
                v-if="article"
                class="max-w-prose text-base text-muted-foreground"
              >
                {{ article.intro }}
              </p>
            </div>
            <template v-if="article">
              <section
                v-for="block in article.sections"
                :key="block.title"
                class="space-y-3"
              >
                <h3
                  :id="block.id"
                  :data-guide-section="block.id"
                  tabindex="-1"
                  class="text-lg font-semibold focus:outline-none"
                >
                  {{ block.title }}
                </h3>
                <p
                  v-for="paragraph in block.paragraphs"
                  :key="paragraph"
                  class="max-w-prose"
                >
                  {{ paragraph }}
                </p>
                <ol
                  v-if="block.steps?.length"
                  class="max-w-prose list-decimal space-y-2 pl-5 marker:font-semibold marker:text-muted-foreground"
                >
                  <li
                    v-for="step in block.steps"
                    :key="step"
                    class="pl-1"
                  >
                    {{ step }}
                  </li>
                </ol>
                <figure
                  v-for="figure in block.figures"
                  :key="figure.file"
                  class="space-y-2"
                >
                  <img
                    :src="`/help-screenshots/${figure.file}`"
                    :alt="figure.alt"
                    :width="figure.width"
                    :height="figure.height"
                    loading="lazy"
                    decoding="async"
                    class="h-auto max-w-full rounded-lg border"
                  >
                  <figcaption class="flex flex-wrap items-baseline gap-x-3 gap-y-1 text-muted-foreground">
                    <span>{{ figure.caption }}</span>
                    <a
                      :href="`/help-screenshots/${figure.file}`"
                      target="_blank"
                      rel="noopener noreferrer"
                      class="shrink-0 rounded-sm underline underline-offset-4 hover:text-foreground focus-visible:outline-2 focus-visible:outline-ring"
                    >
                      Full-size screenshot <span class="sr-only">(opens in a new tab)</span>
                    </a>
                  </figcaption>
                </figure>
              </section>
            </template>
            <p v-else-if="!active">
              This help link does not match an article in this version. Open the guide contents to find an available topic.
            </p>
            <div
              v-else-if="failed"
              class="space-y-2"
            >
              <p role="alert">
                This article could not be loaded.
              </p>
              <Button
                variant="outline"
                size="sm"
                @click="retry++"
              >
                Try again
              </Button>
            </div>
            <p
              v-else
              role="status"
            >
              Loading article…
            </p>
            <a
              v-if="active"
              :href="guideHref({ topic: active.topic, section })"
              target="_blank"
              rel="noopener noreferrer"
              class="inline-flex items-center gap-1.5 rounded-sm text-muted-foreground underline underline-offset-4 hover:text-foreground focus-visible:outline-2 focus-visible:outline-ring"
            >
              <ExternalLink
                aria-hidden="true"
                class="size-3.5"
              />
              Article permalink <span class="sr-only">(opens in a new tab)</span>
            </a>
            <a
              v-else
              :href="guideHref({ topic: 'home' })"
              class="text-primary-text underline underline-offset-4"
              @click.prevent="select('home')"
            >Open guide contents</a>
          </article>
        </div>
      </div>
    </DialogContent>
  </Dialog>
</template>
