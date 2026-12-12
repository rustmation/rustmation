<script setup lang="ts">
import { computed, ref } from 'vue'
import { useRoute } from 'vue-router'

import { errorMessage, teamClient } from '@/api/client'
import AppLogo from '@/components/AppLogo.vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import GuideLink from '@/help/GuideLink.vue'
import { useAuthStore } from '@/stores/auth'

const route = useRoute()
const auth = useAuthStore()
const token = computed(() => route.hash.slice(1))
const name = ref('')
const password = ref('')
const error = ref('')
const busy = ref(false)

async function accept() {
  busy.value = true
  error.value = ''
  try {
    if (auth.loggedIn) {
      const { tenantId } = await teamClient.acceptInvitation({ token: token.value })
      await teamClient.switchTenant({ tenantId })
    } else {
      await teamClient.redeemInvitation({ token: token.value, displayName: name.value, password: password.value })
    }
    window.location.replace('/flows')
  } catch (cause) {
    error.value = errorMessage(cause)
    busy.value = false
  }
}
</script>

<template>
  <section class="mx-auto max-w-md space-y-4 p-6">
    <AppLogo variant="claim" />
    <div class="flex items-center justify-between gap-2">
      <h1 class="text-xl font-semibold">
        Sign in
      </h1>
      <GuideLink v-if="!auth.loggedIn" />
    </div>
    <p v-if="!token">
      Open the invitation link shared by your team administrator.
    </p>
    <form
      v-else
      class="space-y-4"
      @submit.prevent="accept"
    >
      <p v-if="auth.loggedIn">
        Accept this invitation as {{ auth.user?.email }}.
      </p>
      <template v-else>
        <p>Set up your account to join the team.</p>
        <div class="space-y-2">
          <Label for="invitation-name">Display name</Label>
          <Input
            id="invitation-name"
            v-model="name"
            autocomplete="name"
          />
        </div>
        <div class="space-y-2">
          <Label for="invitation-password">Password</Label>
          <Input
            id="invitation-password"
            v-model="password"
            type="password"
            required
            minlength="8"
            autocomplete="new-password"
          />
        </div>
      </template>
      <p
        v-if="error"
        role="alert"
        class="text-sm text-destructive"
      >
        {{ error }}
      </p>
      <div class="flex items-center gap-4">
        <Button
          type="submit"
          :disabled="busy"
        >
          Accept invitation
        </Button>
        <RouterLink
          v-if="!auth.loggedIn"
          :to="{ name: 'login', query: { redirect: route.fullPath } }"
          class="text-sm underline"
        >
          Sign in to an existing account
        </RouterLink>
      </div>
    </form>
  </section>
</template>
