import axios from 'axios'

// Commands go through plain REST calls; live state arrives via server-sent
// events (see store.js).
const http = axios.create({ baseURL: '/api', timeout: 10000 })

const data = (p) => p.then((r) => r.data)

export const EVENTS_URL = '/api/events'

export const api = {
  health: () => data(http.get('/health')),
  status: () => data(http.get('/status')),
  nodes: () => data(http.get('/nodes')),
  config: () => data(http.get('/config')),
  /** Partial update – only the given fields change. */
  patchConfig: (patch) => data(http.patch('/config', patch)),
  setVolume: (id, volume) => data(http.put(`/nodes/${id}/volume`, { volume })),
  setMute: (id, muted) => data(http.put(`/nodes/${id}/mute`, { muted })),
  /** Master volume of all active outputs (keeps their balance). */
  setMasterVolume: (volume) => data(http.put('/outputs/volume', { volume })),
}

export function errorMessage(err) {
  return err?.response?.data?.error ?? err?.message ?? String(err)
}
