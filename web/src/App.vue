<script setup>
import { onBeforeUnmount, onMounted } from 'vue'
import { useRoute } from 'vue-router'
import { connect, disconnect, state } from './store'

const route = useRoute()

onMounted(connect)
onBeforeUnmount(disconnect)
</script>

<template>
  <div class="mx-auto max-w-6xl px-4 py-6 sm:py-8">
    <header class="mb-6 flex items-center justify-between gap-4">
      <router-link to="/" class="flex min-w-0 items-center gap-3">
        <img src="/favicon.svg" alt="" class="h-9 w-9 shrink-0" />
        <span class="min-w-0">
          <span class="block truncate text-lg font-bold tracking-tight text-stone-50 sm:text-xl">Turntable Streamer</span>
          <span v-if="state.health?.backend === 'mock'" class="rounded bg-fuchsia-500/15 px-1.5 py-0.5 text-[10px] font-medium uppercase text-fuchsia-300">
            mock backend
          </span>
        </span>
      </router-link>

      <div class="flex items-center gap-3">
        <span
          v-if="!state.connected"
          class="hidden items-center gap-1.5 rounded-full border border-stone-700 px-3 py-1 text-xs text-stone-400 sm:inline-flex"
          role="status"
        >
          <span class="h-2 w-2 animate-pulse rounded-full bg-stone-500" /> Reconnecting…
        </span>
        <router-link v-if="route.name !== 'settings'" to="/settings" class="btn-ghost" data-testid="open-settings">
          <svg viewBox="0 0 24 24" class="h-4 w-4" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
            <path d="M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6Z" />
            <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06A1.65 1.65 0 0 0 4.68 15a1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06A1.65 1.65 0 0 0 9 4.68a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06A1.65 1.65 0 0 0 19.4 9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1Z" />
          </svg>
          Settings
        </router-link>
        <router-link v-else to="/" class="btn-ghost" data-testid="close-settings">
          <svg viewBox="0 0 24 24" class="h-4 w-4" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
            <path d="m15 18-6-6 6-6" />
          </svg>
          Back
        </router-link>
      </div>
    </header>

    <div
      v-if="state.health?.settings_error"
      class="mb-6 rounded-xl border border-amber-500/40 bg-amber-500/10 px-4 py-3 text-sm text-amber-200"
      role="alert"
    >
      <b>Settings are not being saved.</b> Changes work until the next restart. {{ state.health.settings_error }}
    </div>

    <router-view />

    <footer class="mt-10 text-center text-xs text-stone-600">
      turntable-streamer · open source, MIT licensed
      <span v-if="route.name === 'settings' && state.health?.settings_file" class="block pt-1">
        Settings are saved automatically to <code class="text-stone-500">{{ state.health.settings_file }}</code>
      </span>
    </footer>

    <transition
      enter-from-class="translate-y-4 opacity-0"
      enter-active-class="transition"
      leave-to-class="translate-y-4 opacity-0"
      leave-active-class="transition"
    >
      <div
        v-if="state.toast"
        class="fixed bottom-4 left-1/2 z-50 max-w-[calc(100%-2rem)] -translate-x-1/2 rounded-xl border border-red-500/40 bg-stone-900 px-4 py-3 text-sm text-red-200 shadow-xl"
        role="alert"
      >
        {{ state.toast }}
      </div>
    </transition>
  </div>
</template>
