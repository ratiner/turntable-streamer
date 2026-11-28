<script setup>
import { computed } from 'vue'
import KindBadge from './KindBadge.vue'
import VolumeSlider from './VolumeSlider.vue'

const props = defineProps({
  inputs: { type: Array, default: () => [] },
  selected: { type: String, default: null },
  loading: { type: Boolean, default: false },
})
const emit = defineEmits(['select', 'volume', 'mute'])

const selectedMissing = computed(() => props.selected && !props.inputs.some((n) => n.key === props.selected))
</script>

<template>
  <section class="card">
    <h2 class="card-title">
      Input
      <button v-if="selected" class="text-xs font-normal normal-case tracking-normal text-stone-500 hover:text-stone-300" @click="emit('select', null)">
        clear
      </button>
    </h2>

    <p v-if="loading && !inputs.length" class="text-sm text-stone-500">Loading devices…</p>
    <p v-else-if="!inputs.length" class="text-sm text-stone-500">No audio inputs found.</p>

    <ul class="space-y-2">
      <li v-if="selectedMissing" class="rounded-xl border border-red-500/30 bg-red-500/5 p-3">
        <div class="flex items-center gap-2">
          <KindBadge kind="offline" />
          <span class="truncate text-sm text-stone-300" :title="selected">{{ selected }}</span>
        </div>
        <p class="mt-1 text-xs text-stone-500">The selected input is not present right now.</p>
      </li>

      <li
        v-for="n in inputs"
        :key="n.name"
        class="rounded-xl border p-3 transition"
        :class="n.selected ? 'border-amber-500/50 bg-amber-500/5' : 'border-stone-800 hover:border-stone-700'"
      >
        <label class="flex cursor-pointer items-start gap-3">
          <input
            type="radio"
            name="input"
            class="mt-1 accent-amber-500"
            :checked="n.selected"
            @change="emit('select', n.key)"
          />
          <span class="min-w-0 flex-1">
            <span class="flex items-center gap-2">
              <span class="truncate font-medium text-stone-100">{{ n.description }}</span>
              <KindBadge :kind="n.kind" />
            </span>
            <span class="block truncate text-xs text-stone-500" :title="n.name">{{ n.name }}</span>
          </span>
        </label>
        <VolumeSlider
          class="mt-3 pl-7"
          :model-value="n.volume"
          :muted="n.muted"
          :max="1.5"
          @commit="(v) => emit('volume', n, v)"
          @toggle-mute="(m) => emit('mute', n, m)"
        />
      </li>
    </ul>
  </section>
</template>
