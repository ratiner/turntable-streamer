<script setup>
import { computed } from 'vue'

// status.icecast from the server
const props = defineProps({ status: { type: Object, default: null } })

const LOOK = {
  disabled: { label: 'Off', dot: 'bg-stone-500', text: 'text-stone-400' },
  standby: { label: 'Standby', dot: 'bg-stone-500', text: 'text-stone-400' },
  connecting: { label: 'Connecting…', dot: 'bg-amber-400 animate-pulse', text: 'text-amber-300' },
  streaming: { label: 'On air', dot: 'bg-emerald-400', text: 'text-emerald-300' },
  error: { label: 'Not streaming', dot: 'bg-red-500', text: 'text-red-300' },
}
const look = computed(() => LOOK[props.status?.state] ?? LOOK.disabled)
</script>

<template>
  <span class="inline-flex items-center gap-1.5 text-xs font-medium" :class="look.text" data-testid="icecast-state">
    <span class="h-2 w-2 rounded-full" :class="look.dot" />
    {{ look.label }}
  </span>
</template>
