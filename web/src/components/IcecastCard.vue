<script setup>
import { computed, reactive, ref, watch } from 'vue'
import { icecastListenUrl } from '../store'
import IcecastState from './IcecastState.vue'

const props = defineProps({
  settings: { type: Object, default: null }, // config.icecast (password replaced by password_set)
  status: { type: Object, default: null }, // status.icecast
  saving: { type: Boolean, default: false },
})
const emit = defineEmits(['save'])

const FIELDS = ['host', 'port', 'mount', 'bitrate_kbps']
const form = reactive({ host: '127.0.0.1', port: 8000, mount: '/listen', bitrate_kbps: 320 })
// The server never sends the password back; this only holds a new one being typed.
const password = ref('')
const showPassword = ref(false)

watch(
  () => props.settings,
  (s) => s && FIELDS.forEach((k) => (form[k] = s[k])),
  { immediate: true },
)
const dirty = computed(
  () => !!props.settings && (password.value !== '' || FIELDS.some((k) => String(form[k]) !== String(props.settings[k]))),
)

function toggle() {
  emit('save', { enabled: !props.settings?.enabled })
}
function save() {
  const patch = { host: form.host.trim(), port: Number(form.port), mount: form.mount.trim(), bitrate_kbps: Number(form.bitrate_kbps) }
  if (password.value !== '') patch.password = password.value
  emit('save', patch)
  password.value = ''
  showPassword.value = false
}

const hint = computed(() => {
  const s = props.status
  if (!props.settings?.enabled) return 'Streams the input as MP3 to your Icecast2 server while streaming is on.'
  if (!s) return ''
  if (s.state === 'standby') return 'Starts when you switch streaming on.'
  if (s.state === 'error') return s.error + (s.retry_in_secs ? ` – retrying in ${s.retry_in_secs}s` : '')
  if (s.state === 'connecting') return s.error ? `Reconnecting… (last error: ${s.error})` : 'Connecting to the server…'
  return 'Sending audio to the server. Listeners stay connected between records.'
})
</script>

<template>
  <section class="card">
    <h2 class="card-title">
      <span class="flex items-center gap-3">
        Icecast2
        <IcecastState v-if="settings?.enabled" :status="status" />
      </span>
      <button
        type="button"
        role="switch"
        :aria-checked="!!settings?.enabled"
        aria-label="Icecast streaming"
        class="relative h-6 w-11 rounded-full transition disabled:opacity-50"
        :class="settings?.enabled ? 'bg-amber-500' : 'bg-stone-700'"
        :disabled="!settings || saving"
        data-testid="icecast-toggle"
        @click="toggle"
      >
        <span class="absolute top-0.5 left-0.5 h-5 w-5 rounded-full bg-white transition" :class="{ 'translate-x-5': settings?.enabled }" />
      </button>
    </h2>

    <p
      class="mb-4 rounded-lg border p-3 text-xs"
      :class="settings?.enabled && status?.state === 'error' ? 'border-red-500/30 bg-red-500/5 text-red-300' : 'border-stone-800 bg-stone-950/60 text-stone-400'"
      data-testid="icecast-hint"
    >
      {{ hint }}
      <span v-if="settings?.enabled && icecastListenUrl" class="mt-1 block text-stone-400">
        Listen at
        <a :href="icecastListenUrl" target="_blank" rel="noopener" class="break-all text-amber-300 hover:underline">{{ icecastListenUrl }}</a>
      </span>
    </p>

    <form class="grid grid-cols-2 gap-3" @submit.prevent="save">
      <label class="col-span-2 block sm:col-span-1">
        <span class="mb-1 block text-sm text-stone-300">Host</span>
        <input v-model="form.host" class="field" required autocomplete="off" />
      </label>
      <label class="block">
        <span class="mb-1 block text-sm text-stone-300">Port</span>
        <input v-model.number="form.port" type="number" min="1" max="65535" class="field" required />
      </label>
      <label class="block">
        <span class="mb-1 block text-sm text-stone-300">Mount</span>
        <input v-model="form.mount" class="field" required pattern="/.*" title="Starts with /, e.g. /listen" />
      </label>
      <label class="block">
        <span class="mb-1 block text-sm text-stone-300">Bitrate (kbps)</span>
        <select v-model.number="form.bitrate_kbps" class="field">
          <option v-for="b in [96, 128, 160, 192, 256, 320]" :key="b" :value="b">{{ b }}</option>
        </select>
      </label>
      <label class="col-span-2 block">
        <span class="mb-1 flex items-center justify-between text-sm text-stone-300">
          Source password
          <span class="text-xs" :class="settings?.password_set ? 'text-emerald-300/80' : 'text-amber-300/80'">
            {{ settings?.password_set ? 'saved' : 'not set' }}
          </span>
        </span>
        <span class="flex gap-2">
          <input
            v-model="password"
            :type="showPassword ? 'text' : 'password'"
            class="field"
            autocomplete="new-password"
            :placeholder="settings?.password_set ? '•••••••• (leave empty to keep)' : 'source-password from icecast.xml'"
            data-testid="icecast-password"
          />
          <button type="button" class="btn-ghost shrink-0" :aria-pressed="showPassword" @click="showPassword = !showPassword">
            {{ showPassword ? 'Hide' : 'Show' }}
          </button>
        </span>
      </label>
      <div class="col-span-2 flex justify-end">
        <button type="submit" class="btn-primary" :disabled="!dirty || saving">Save</button>
      </div>
    </form>
  </section>
</template>
