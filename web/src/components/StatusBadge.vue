<script setup>
import { computed } from 'vue'

const props = defineProps({
  state: { type: String, default: null }, // streaming | no_signal | disabled
  reason: { type: String, default: '' },
})

const look = computed(
  () =>
    ({
      streaming: { label: 'Streaming', dot: 'bg-emerald-400', ring: 'border-emerald-500/40 bg-emerald-500/10 text-emerald-300', pulse: true },
      no_signal: { label: 'No signal', dot: 'bg-red-500', ring: 'border-red-500/40 bg-red-500/10 text-red-300', pulse: false },
      disabled: { label: 'Disabled', dot: 'bg-stone-500', ring: 'border-stone-600 bg-stone-800/60 text-stone-400', pulse: false },
    })[props.state] ?? { label: 'Connecting…', dot: 'bg-stone-600', ring: 'border-stone-700 text-stone-500', pulse: false },
)
</script>

<template>
  <div class="flex flex-col items-start gap-1 sm:items-end">
    <span
      class="inline-flex items-center gap-2 rounded-full border px-4 py-1.5 text-sm font-semibold"
      :class="look.ring"
      data-testid="status-badge"
    >
      <span class="relative flex h-3 w-3">
        <span v-if="look.pulse" class="absolute inline-flex h-full w-full animate-ping rounded-full opacity-60" :class="look.dot" />
        <span class="relative inline-flex h-3 w-3 rounded-full" :class="look.dot" />
      </span>
      {{ look.label }}
    </span>
    <span v-if="reason" class="text-xs text-stone-500">{{ reason }}</span>
  </div>
</template>
