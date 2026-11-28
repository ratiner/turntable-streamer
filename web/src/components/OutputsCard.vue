<script setup>
import { computed } from 'vue'
import KindBadge from './KindBadge.vue'
import VolumeSlider from './VolumeSlider.vue'

const props = defineProps({
  outputs: { type: Array, default: () => [] },
  selected: { type: Array, default: () => [] }, // configured output names
  loopbacks: { type: Array, default: () => [] },
  loading: { type: Boolean, default: false },
})
const emit = defineEmits(['toggle', 'volume', 'mute'])

const ORDER = ['network', 'local', 'bluetooth', 'virtual']
const TITLES = { network: 'Network / AirPlay', local: 'Local', bluetooth: 'Bluetooth', virtual: 'Virtual' }

const groups = computed(() =>
  ORDER.map((kind) => ({ kind, title: TITLES[kind], nodes: props.outputs.filter((n) => n.kind === kind) })).filter(
    (g) => g.nodes.length,
  ),
)
const offline = computed(() => props.selected.filter((key) => !props.outputs.some((n) => n.key === key)))
const route = (name) => props.loopbacks.find((l) => l.output === name)

function uptime(ms) {
  if (!ms) return ''
  const s = Math.max(0, Math.floor((Date.now() - ms) / 1000))
  const m = Math.floor(s / 60)
  return m ? `${m}m ${s % 60}s` : `${s}s`
}
</script>

<template>
  <section class="card">
    <h2 class="card-title">
      Outputs
      <span class="text-xs font-normal normal-case tracking-normal text-stone-500">{{ selected.length }} selected</span>
    </h2>

    <p v-if="loading && !outputs.length" class="text-sm text-stone-500">Loading devices…</p>
    <p v-else-if="!outputs.length && !offline.length" class="text-sm text-stone-500">No audio outputs found.</p>

    <div v-if="offline.length" class="mb-4">
      <h3 class="mb-2 text-xs font-medium text-stone-500">Selected but offline</h3>
      <ul class="space-y-2">
        <li v-for="name in offline" :key="name" class="flex items-center gap-3 rounded-xl border border-red-500/30 bg-red-500/5 p-3">
          <input type="checkbox" class="accent-amber-500" checked @change="emit('toggle', name, false)" />
          <KindBadge kind="offline" />
          <span class="truncate text-sm text-stone-300" :title="name">{{ name }}</span>
        </li>
      </ul>
    </div>

    <div v-for="g in groups" :key="g.kind" class="mb-4 last:mb-0">
      <h3 class="mb-2 text-xs font-medium text-stone-500">{{ g.title }}</h3>
      <ul class="space-y-2">
        <li
          v-for="n in g.nodes"
          :key="n.name"
          class="rounded-xl border p-3 transition"
          :class="n.selected ? 'border-amber-500/50 bg-amber-500/5' : 'border-stone-800 hover:border-stone-700'"
        >
          <label class="flex cursor-pointer items-start gap-3">
            <input
              type="checkbox"
              class="mt-1 accent-amber-500"
              :checked="n.selected"
              @change="(e) => emit('toggle', n.key, e.target.checked)"
            />
            <span class="min-w-0 flex-1">
              <span class="flex items-center gap-2">
                <span class="truncate font-medium text-stone-100">{{ n.description }}</span>
                <KindBadge :kind="n.kind" />
              </span>
              <span class="block truncate text-xs text-stone-500" :title="n.name">{{ n.name }}</span>
            </span>
            <span v-if="route(n.name)" class="shrink-0 text-right text-[11px]">
              <span v-if="route(n.name).running" class="inline-flex items-center gap-1 text-emerald-300" :title="route(n.name).pid ? `pw-loopback pid ${route(n.name).pid}` : 'loopback running'">
                <span class="h-2 w-2 rounded-full bg-emerald-400" /> live {{ uptime(route(n.name).started_at) }}
              </span>
              <span v-else class="inline-flex items-center gap-1 text-red-300" :title="route(n.name).error">
                <span class="h-2 w-2 rounded-full bg-red-500" /> retrying
              </span>
            </span>
          </label>
          <p v-if="route(n.name)?.error" class="mt-1 pl-7 text-xs text-red-300/80">{{ route(n.name).error }}</p>
          <VolumeSlider
            class="mt-3 pl-7"
            :model-value="n.volume"
            :muted="n.muted"
            :max="1"
            @commit="(v) => emit('volume', n, v)"
            @toggle-mute="(m) => emit('mute', n, m)"
          />
        </li>
      </ul>
    </div>
  </section>
</template>
