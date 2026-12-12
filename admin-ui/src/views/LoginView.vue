<script setup lang="ts">
import { CircleAlert, LogIn } from '@lucide/vue'
import { computed, onMounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'

import { errorMessage } from '@/api/client'
import AppLogo from '@/components/AppLogo.vue'
import { Alert, AlertDescription } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import GuideLink from '@/help/GuideLink.vue'
import { useAuthStore } from '@/stores/auth'

const auth = useAuthStore()
const router = useRouter()
const route = useRoute()

const email = ref('')
const password = ref('')
const error = ref('')
const busy = ref(false)
const provider = ref<string>()
const redirect = computed(() => {
  const path = route.query.redirect
  return typeof path === 'string' && path.startsWith('/') && !path.startsWith('//') && !path.includes('\\') ? path : '/flows'
})
const oidcUrl = computed(() => `/auth/oidc/start?next=${encodeURIComponent(redirect.value)}`)

onMounted(async () => {
  const result = await fetch('/auth/oidc').then(async (reply) => {
    const data: unknown = reply.ok ? await reply.json() : null
    return data
  }).catch(() => null)
  if (result && typeof result === 'object' && 'label' in result && typeof result.label === 'string') {
    provider.value = result.label
  }
})

async function submit() {
  error.value = ''
  busy.value = true
  try {
    await auth.login(email.value, password.value)
    if (redirect.value.startsWith('/oauth/authorize?')) window.location.assign(redirect.value)
    else await router.replace(redirect.value)
  } catch (err) {
    error.value = errorMessage(err)
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <div class="flex min-h-full flex-col items-center justify-center gap-6 py-6">
    <AppLogo variant="claim" />
    <form
      class="flex w-[min(360px,90vw)] flex-col gap-3 rounded-xl border bg-card p-8 shadow-sm"
      @submit.prevent="submit"
    >
      <div class="mb-2 flex items-center justify-between gap-2">
        <h1 class="text-xl font-semibold">
          Sign in
        </h1>
        <GuideLink v-if="!auth.loggedIn" />
      </div>
      <Alert
        v-if="error"
        variant="destructive"
      >
        <CircleAlert />
        <AlertDescription>{{ error }}</AlertDescription>
      </Alert>
      <Label for="email">Email</Label>
      <Input
        id="email"
        v-model="email"
        type="email"
        autocomplete="username"
        required
        autofocus
      />
      <Label for="password">Password</Label>
      <Input
        id="password"
        v-model="password"
        type="password"
        autocomplete="current-password"
        required
      />
      <Button
        type="submit"
        class="mt-2"
        :disabled="busy"
      >
        <LogIn /> Sign in
      </Button>
      <Button
        v-if="provider"
        as="a"
        variant="outline"
        :href="oidcUrl"
      >
        Sign in with {{ provider }}
      </Button>
    </form>
  </div>
</template>
