<script setup>
import IcecastCard from '../components/IcecastCard.vue'
import InputCard from '../components/InputCard.vue'
import LevelMeter from '../components/LevelMeter.vue'
import OutputsCard from '../components/OutputsCard.vue'
import StatusBadge from '../components/StatusBadge.vue'
import WatcherCard from '../components/WatcherCard.vue'
import { patchConfig, selectInput, setMute, setVolume, state, toggleOutput } from '../store'

const loading = () => !state.connected && !state.nodes.inputs.length
</script>

<template>
  <div>
    <div class="mb-6 flex flex-wrap items-end justify-between gap-3">
      <div>
        <h1 class="text-2xl font-bold tracking-tight text-stone-50">Settings</h1>
        <p class="text-sm text-stone-500">Changes apply immediately and are saved automatically.</p>
      </div>
      <StatusBadge :state="state.connected ? state.status?.state : null" :reason="state.connected ? state.status?.reason : 'Reconnecting…'" />
    </div>

    <p v-if="state.nodes.error" class="mb-6 rounded-xl border border-red-500/40 bg-red-500/10 px-4 py-3 text-sm text-red-200" role="alert">
      Cannot read audio devices: {{ state.nodes.error }}
    </p>

    <section class="card mb-6">
      <div class="mb-4">
        <h2 class="text-sm font-semibold uppercase tracking-wider text-stone-400">Input level</h2>
        <p class="text-xs text-stone-500">
          <template v-if="state.status?.silent_secs != null">
            Quiet for {{ state.status.silent_secs.toFixed(0) }}s — stopping after {{ state.status.silence_timeout_secs }}s
          </template>
          <template v-else-if="state.status && !state.status.input">Select an input to start metering</template>
          <template v-else-if="state.status && !state.status.meter_running">Meter not running</template>
          <template v-else>Live level of the selected input</template>
        </p>
      </div>
      <LevelMeter :level="state.status?.level" :threshold="state.status?.threshold_db ?? -50" :active="!!state.status?.signal_present" />
    </section>

    <div class="grid grid-cols-1 gap-6 lg:grid-cols-2">
      <div class="space-y-6">
        <InputCard
          :inputs="state.nodes.inputs"
          :selected="state.config?.input"
          :loading="loading()"
          @select="selectInput"
          @volume="setVolume"
          @mute="setMute"
        />
        <WatcherCard :settings="state.config?.watcher" :saving="state.saving" @save="(watcher) => patchConfig({ watcher })" />
      </div>
      <div class="space-y-6">
        <OutputsCard
          :outputs="state.nodes.outputs"
          :selected="state.config?.outputs ?? []"
          :loopbacks="state.status?.loopbacks ?? []"
          :loading="loading()"
          @toggle="toggleOutput"
          @volume="setVolume"
          @mute="setMute"
        />
        <IcecastCard
          :settings="state.config?.icecast"
          :status="state.status?.icecast"
          :saving="state.saving"
          @save="(icecast) => patchConfig({ icecast })"
        />
      </div>
    </div>
  </div>
</template>
