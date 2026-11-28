<script setup>
import { computed, reactive, watch } from 'vue'

const props = defineProps({
  settings: { type: Object, default: null }, // config.watcher
  saving: { type: Boolean, default: false },
})
const emit = defineEmits(['save'])

const form = reactive({ threshold_db: -50, attack_ms: 300, silence_timeout_secs: 15, latency_ms: 60 })
watch(
  () => props.settings,
  (s) => s && Object.assign(form, s),
  { immediate: true },
)
const dirty = computed(() => props.settings && Object.keys(form).some((k) => Number(form[k]) !== props.settings[k]))

function save() {
  emit('save', {
    threshold_db: Number(form.threshold_db),
    attack_ms: Number(form.attack_ms),
    silence_timeout_secs: Number(form.silence_timeout_secs),
    latency_ms: Number(form.latency_ms),
  })
}
</script>

<template>
  <section class="card">
    <h2 class="card-title">Input watcher</h2>
    <form class="space-y-4" @submit.prevent="save">
      <label class="block">
        <span class="mb-1 flex justify-between text-sm text-stone-300">
          Detection threshold <span class="tabular-nums text-stone-400">{{ form.threshold_db }} dBFS</span>
        </span>
        <input v-model.number="form.threshold_db" type="range" min="-90" max="-10" step="1" class="w-full" />
        <span class="text-xs text-stone-500">RMS level above which the input counts as playing. Set it just above your needle-down noise floor.</span>
      </label>

      <div class="grid grid-cols-1 gap-3 sm:grid-cols-3">
        <label class="block">
          <span class="mb-1 block text-sm text-stone-300">Silence timeout (s)</span>
          <input v-model.number="form.silence_timeout_secs" type="number" min="1" max="3600" class="field" />
        </label>
        <label class="block">
          <span class="mb-1 block text-sm text-stone-300">Attack (ms)</span>
          <input v-model.number="form.attack_ms" type="number" min="0" max="10000" step="50" class="field" />
        </label>
        <label class="block">
          <span class="mb-1 block text-sm text-stone-300">Loopback latency (ms)</span>
          <input v-model.number="form.latency_ms" type="number" min="1" max="2000" class="field" />
        </label>
      </div>
      <p class="text-xs text-stone-500">
        Loopbacks stop after the input has been silent for the timeout. Changing latency restarts running loopbacks.
      </p>

      <div class="flex justify-end gap-2">
        <button type="button" class="btn-ghost" :disabled="!dirty || saving" @click="Object.assign(form, settings)">Reset</button>
        <button type="submit" class="btn-primary" :disabled="!dirty || saving">Save</button>
      </div>
    </form>
  </section>
</template>
