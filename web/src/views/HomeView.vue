<script setup>
import { computed } from 'vue'
import KindBadge from '../components/KindBadge.vue'
import IcecastState from '../components/IcecastState.vue'
import VolumeSlider from '../components/VolumeSlider.vue'
import { activeOutputs, icecastListenUrl, offlineOutputs, setMasterVolume, setMute, setStreaming, setVolume, state } from '../store'

const LOOK = {
  streaming: { label: 'Streaming', text: 'text-emerald-300', ring: 'border-emerald-500/40 bg-emerald-500/5', label_fill: '#10b981' },
  no_signal: { label: 'No Signal', text: 'text-red-300', ring: 'border-red-500/40 bg-red-500/5', label_fill: '#ef4444' },
  disabled: { label: 'Disabled', text: 'text-stone-400', ring: 'border-stone-800 bg-stone-900/70', label_fill: '#78716c' },
}
const UNKNOWN = { label: 'Connecting…', text: 'text-stone-500', ring: 'border-stone-800 bg-stone-900/70', label_fill: '#57534e' }

const look = computed(() => (state.connected && LOOK[state.status?.state]) || UNKNOWN)
const streaming = computed(() => state.connected && state.status?.state === 'streaming')
const enabled = computed(() => !!state.config?.streaming_enabled)

const route = (name) => state.status?.loopbacks?.find((l) => l.output === name)
</script>

<template>
  <div class="mx-auto max-w-2xl space-y-6">
    <!-- Streaming on/off + status -->
    <section class="rounded-3xl border p-6 shadow-lg shadow-black/20 transition-colors sm:p-8" :class="look.ring">
      <div class="flex flex-col items-center gap-6 sm:flex-row sm:justify-between">
        <div class="flex items-center gap-5">
          <svg viewBox="0 0 64 64" class="h-20 w-20 shrink-0 sm:h-24 sm:w-24" :class="{ 'spin-record': streaming }" aria-hidden="true">
            <circle cx="32" cy="32" r="30" fill="#1c1917" stroke="#292524" stroke-width="2" />
            <circle v-for="r in [26, 22, 18]" :key="r" cx="32" cy="32" :r="r" fill="none" stroke="#44403c" stroke-width="0.8" />
            <circle cx="32" cy="32" r="10" :fill="look.label_fill" class="transition-colors" />
            <circle cx="32" cy="32" r="1.8" fill="#1c1917" />
            <rect x="30" y="23" width="4" height="3" rx="1" fill="#1c1917" opacity="0.5" />
          </svg>
          <div>
            <p class="text-xs font-semibold uppercase tracking-widest text-stone-500">Status</p>
            <p class="text-3xl font-bold tracking-tight sm:text-4xl" :class="look.text" data-testid="home-status" aria-live="polite">
              {{ look.label }}
            </p>
            <p v-if="state.connected && state.status?.reason" class="mt-1 text-sm text-stone-500">{{ state.status.reason }}</p>
          </div>
        </div>

        <button
          type="button"
          role="switch"
          :aria-checked="enabled"
          aria-label="Streaming"
          class="group flex shrink-0 flex-col items-center gap-2 disabled:opacity-50"
          :disabled="!state.config || state.saving"
          data-testid="streaming-toggle"
          @click="setStreaming(!enabled)"
        >
          <span class="relative h-10 w-[4.5rem] rounded-full transition" :class="enabled ? 'bg-emerald-500' : 'bg-stone-700 group-hover:bg-stone-600'">
            <span class="absolute top-1 left-1 h-8 w-8 rounded-full bg-white shadow transition" :class="{ 'translate-x-8': enabled }" />
          </span>
          <span class="text-xs font-medium uppercase tracking-wider text-stone-400">Streaming {{ enabled ? 'on' : 'off' }}</span>
        </button>
      </div>
    </section>

    <!-- Active outputs + master volume -->
    <section class="card">
      <h2 class="card-title">
        Outputs
        <span class="text-xs font-normal normal-case tracking-normal text-stone-500">{{ activeOutputs.length }} active</span>
      </h2>

      <template v-if="activeOutputs.length">
        <div class="mb-5 rounded-xl border border-amber-500/30 bg-amber-500/5 p-4" data-testid="master-volume">
          <p class="mb-2 text-sm font-semibold text-stone-100">Master volume</p>
          <VolumeSlider :model-value="state.nodes.master_volume" :max="1" @commit="setMasterVolume" />
          <p class="mt-1 text-xs text-stone-500">Moves all active outputs together and keeps their balance.</p>
        </div>

        <ul class="space-y-3">
          <li v-for="n in activeOutputs" :key="n.name" class="rounded-xl border border-stone-800 p-3">
            <div class="mb-2 flex items-center gap-2">
              <span class="min-w-0 flex-1 truncate font-medium text-stone-100" :title="n.name">{{ n.description }}</span>
              <KindBadge :kind="n.kind" />
              <span v-if="route(n.name)?.running" class="inline-flex items-center gap-1 text-[11px] text-emerald-300">
                <span class="h-2 w-2 rounded-full bg-emerald-400" /> live
              </span>
            </div>
            <VolumeSlider
              :model-value="n.volume"
              :muted="n.muted"
              :max="1"
              @commit="(v) => setVolume(n, v)"
              @toggle-mute="(m) => setMute(n, m)"
            />
          </li>
          <li
            v-for="name in offlineOutputs"
            :key="name"
            class="flex items-center gap-2 rounded-xl border border-dashed border-stone-800 p-3 text-stone-500"
          >
            <span class="min-w-0 flex-1 truncate text-sm" :title="name">{{ name }}</span>
            <KindBadge kind="offline" />
          </li>
        </ul>
      </template>

      <div v-else class="py-6 text-center">
        <p class="text-sm text-stone-400">
          {{ offlineOutputs.length ? 'None of the selected outputs are available right now.' : 'No outputs selected yet.' }}
        </p>
        <router-link to="/settings" class="btn-primary mt-4">Choose outputs</router-link>
      </div>
    </section>

    <!-- Icecast -->
    <section v-if="state.config?.icecast?.enabled" class="card" data-testid="home-icecast">
      <div class="flex items-center gap-3">
        <span class="min-w-0 flex-1">
          <span class="block font-semibold text-stone-100">Icecast2</span>
          <a v-if="icecastListenUrl" :href="icecastListenUrl" target="_blank" rel="noopener" class="block truncate text-xs text-amber-300/90 hover:underline">
            {{ icecastListenUrl }}
          </a>
        </span>
        <IcecastState :status="state.status?.icecast" />
      </div>
      <p v-if="state.status?.icecast?.state === 'error'" class="mt-2 text-xs text-red-300/80">
        {{ state.status.icecast.error }}
        <router-link to="/settings" class="text-stone-300 underline">Settings</router-link>
      </p>
    </section>
  </div>
</template>
