<script setup>
import { computed } from 'vue'

const props = defineProps({
  level: { type: Object, default: null }, // { peak_db, rms_db }
  threshold: { type: Number, default: -50 },
  active: { type: Boolean, default: false },
})

const FLOOR = -70
const pct = (db) => Math.max(0, Math.min(100, ((db - FLOOR) / -FLOOR) * 100))

const rms = computed(() => (props.level ? pct(props.level.rms_db) : 0))
const peak = computed(() => (props.level ? pct(props.level.peak_db) : 0))
const thr = computed(() => pct(props.threshold))
const ticks = [-60, -48, -36, -24, -12, -6, 0]
const fmt = (db) => (db <= -100 ? '-∞' : db.toFixed(1))
</script>

<template>
  <div>
    <div class="relative h-4 overflow-hidden rounded-full bg-stone-800">
      <div
        class="absolute inset-y-0 left-0 rounded-full transition-[width] duration-100 ease-out"
        :class="active ? 'bg-gradient-to-r from-emerald-600 via-emerald-400 to-amber-400' : 'bg-gradient-to-r from-stone-600 to-stone-400'"
        :style="{ width: rms + '%' }"
      />
      <div class="absolute inset-y-0 w-0.5 bg-stone-100/80 transition-[left] duration-100" :style="{ left: peak + '%' }" />
      <div
        class="absolute -inset-y-1 w-0.5 bg-red-400"
        :style="{ left: thr + '%' }"
        :title="`Detection threshold ${threshold} dBFS`"
      />
    </div>
    <div class="relative mt-1 h-4 text-[10px] tabular-nums text-stone-500">
      <span v-for="t in ticks" :key="t" class="absolute -translate-x-1/2" :style="{ left: pct(t) + '%' }">{{ t }}</span>
    </div>
    <div class="mt-1 flex justify-between text-xs text-stone-400">
      <span>
        RMS <b class="tabular-nums text-stone-200">{{ level ? fmt(level.rms_db) : '—' }}</b> dB
        · Peak <b class="tabular-nums text-stone-200">{{ level ? fmt(level.peak_db) : '—' }}</b> dB
      </span>
      <span class="text-red-300/80">threshold {{ threshold }} dB</span>
    </div>
  </div>
</template>
