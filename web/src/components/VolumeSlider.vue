<script setup>
import { ref, watch } from 'vue'

// Volume in wpctl units: 1.0 == 100 %. Emits `commit` while dragging
// (throttled) and once more on release.
const props = defineProps({
  modelValue: { type: Number, default: null },
  max: { type: Number, default: 1.0 },
  disabled: { type: Boolean, default: false },
  muted: { type: Boolean, default: null },
})
const emit = defineEmits(['commit', 'toggle-mute'])

const local = ref(props.modelValue ?? 0)
const dragging = ref(false)
let last = 0
let timer = null

watch(
  () => props.modelValue,
  (v) => {
    if (!dragging.value && v != null) local.value = v
  },
)

function onInput(e) {
  dragging.value = true
  local.value = Number(e.target.value)
  const now = Date.now()
  clearTimeout(timer)
  if (now - last > 200) {
    last = now
    emit('commit', local.value)
  } else {
    timer = setTimeout(() => emit('commit', local.value), 200)
  }
}

function onChange(e) {
  clearTimeout(timer)
  local.value = Number(e.target.value)
  emit('commit', local.value)
  dragging.value = false
}
</script>

<template>
  <div class="flex items-center gap-3">
    <button
      v-if="muted !== null"
      type="button"
      class="shrink-0 rounded-md p-1 text-stone-400 hover:bg-stone-800 hover:text-stone-100 disabled:opacity-40"
      :class="{ 'text-red-400': muted }"
      :title="muted ? 'Unmute' : 'Mute'"
      :disabled="disabled"
      @click="emit('toggle-mute', !muted)"
    >
      <svg v-if="muted" viewBox="0 0 24 24" class="h-4 w-4" fill="none" stroke="currentColor" stroke-width="2">
        <path d="M11 5 6 9H2v6h4l5 4V5Z" /><path d="m22 9-6 6M16 9l6 6" />
      </svg>
      <svg v-else viewBox="0 0 24 24" class="h-4 w-4" fill="none" stroke="currentColor" stroke-width="2">
        <path d="M11 5 6 9H2v6h4l5 4V5Z" /><path d="M15.5 8.5a5 5 0 0 1 0 7M19 5a10 10 0 0 1 0 14" />
      </svg>
    </button>
    <input
      type="range"
      min="0"
      :max="max"
      step="0.01"
      class="h-1.5 w-full cursor-pointer disabled:cursor-not-allowed disabled:opacity-40"
      :class="{ 'opacity-50': muted }"
      :value="local"
      :disabled="disabled || modelValue == null"
      @input="onInput"
      @change="onChange"
    />
    <span class="w-11 shrink-0 text-right text-xs tabular-nums text-stone-400">
      {{ modelValue == null ? '—' : Math.round(local * 100) + '%' }}
    </span>
  </div>
</template>
