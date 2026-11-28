<script setup>
import { computed } from 'vue'

const props = defineProps({ kind: { type: String, required: true } })

const look = computed(
  () =>
    ({
      local: ['Local', 'bg-sky-500/10 text-sky-300 border-sky-500/30'],
      bluetooth: ['Bluetooth', 'bg-indigo-500/10 text-indigo-300 border-indigo-500/30'],
      network: ['Network', 'bg-amber-500/10 text-amber-300 border-amber-500/30'],
      virtual: ['Virtual', 'bg-stone-500/10 text-stone-400 border-stone-600'],
      offline: ['Offline', 'bg-red-500/10 text-red-300 border-red-500/30'],
    })[props.kind] ?? [props.kind, 'border-stone-700 text-stone-400'],
)
</script>

<template>
  <span class="rounded border px-1.5 py-0.5 text-[10px] font-medium uppercase tracking-wide" :class="look[1]">
    {{ look[0] }}
  </span>
</template>
