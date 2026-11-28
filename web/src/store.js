import { computed, reactive } from 'vue'
import { api, errorMessage, EVENTS_URL } from './api'

/**
 * Live application state, fed by the server-sent event stream
 * (`/api/events`). Every view reads from here; nothing polls.
 */
export const state = reactive({
  status: null,
  config: null,
  nodes: { inputs: [], outputs: [], missing: [], master_volume: null, error: null },
  health: null,
  connected: false,
  saving: false,
  toast: null,
})

let source = null

export function connect() {
  if (source) return
  source = new EventSource(EVENTS_URL)
  source.onopen = () => (state.connected = true)
  // EventSource reconnects by itself; the server re-sends a full snapshot.
  source.onerror = () => (state.connected = false)
  for (const name of ['status', 'config', 'nodes', 'health']) {
    source.addEventListener(name, (e) => {
      state[name] = JSON.parse(e.data)
      state.connected = true
    })
  }
}

export function disconnect() {
  source?.close()
  source = null
}

let toastTimer
export function showError(err) {
  state.toast = errorMessage(err)
  clearTimeout(toastTimer)
  toastTimer = setTimeout(() => (state.toast = null), 5000)
}

async function run(fn) {
  try {
    return await fn()
  } catch (e) {
    showError(e)
  }
}

export async function patchConfig(patch) {
  state.saving = true
  try {
    state.config = await api.patchConfig(patch)
  } catch (e) {
    showError(e)
  } finally {
    state.saving = false
  }
}

export const setStreaming = (enabled) => patchConfig({ streaming_enabled: enabled })
export const selectInput = (name) => patchConfig({ input: name })

export function toggleOutput(name, on) {
  const current = state.config?.outputs ?? []
  const outputs = on ? [...new Set([...current, name])] : current.filter((o) => o !== name)
  return patchConfig({ outputs })
}

export const setVolume = (node, volume) => run(() => api.setVolume(node.id, volume))
export const setMute = (node, muted) => run(() => api.setMute(node.id, muted))
export const setMasterVolume = (volume) => run(() => api.setMasterVolume(volume))

/** Selected outputs that currently exist in the audio graph. */
export const activeOutputs = computed(() => state.nodes.outputs.filter((n) => n.selected))
/** Selected outputs that are not present right now. */
export const offlineOutputs = computed(() =>
  (state.config?.outputs ?? []).filter((key) => !state.nodes.outputs.some((n) => n.key === key)),
)

/**
 * Where listeners can tune in. A server on the same machine (127.0.0.1 /
 * localhost) is reachable under the host name this page was loaded from.
 */
export const icecastListenUrl = computed(() => {
  const ice = state.config?.icecast
  if (!ice) return null
  const local = ['127.0.0.1', 'localhost', '::1', '0.0.0.0'].includes(ice.host)
  const host = local ? window.location.hostname : ice.host
  return `http://${host.includes(':') ? `[${host}]` : host}:${ice.port}${ice.mount}`
})
