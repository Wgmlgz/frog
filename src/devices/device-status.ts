import { queryOptions, useQueries, useQuery } from '@tanstack/react-query'
import { invoke } from '@/lib/frog-api'
import type { LampState } from './bedside-lamp/lampState'
import { dishwasherQuery, isDishwasherRunning } from './bosch/bosch-dishwasher'
import { gatesKey, intelpark } from './gate/intelpark'
import { kettleQuery } from './polaris-kettle/polaris-kettle'
import type { Device } from './types'

type KnownStatus = 'offline' | 'connected' | 'idle' | 'active'
export type DeviceStatus = KnownStatus | 'unknown'

function deviceStatusQuery(device: Device) {
  const { id: deviceId, address } = device
  const poll = { staleTime: 5_000, refetchInterval: 15_000, retry: false } as const
  switch (device.type) {
    case 'polaris_kettle':
      // The app-wide kettle monitor already polls this query.
      return queryOptions({
        ...kettleQuery(deviceId),
        select: (state): KnownStatus => state.phase === 'idle' ? 'idle' : 'active',
      })
    case 'bedside_lamp':
    case 'color_bulb':
      return queryOptions({
        ...poll, queryKey: ['lamp-state', deviceId],
        queryFn: () => invoke<LampState>('get_lamp_state', { deviceId }),
        select: (state): KnownStatus => state.power ? 'active' : 'idle',
      })
    case 'frog':
      return queryOptions({
        ...poll, queryKey: ['frog-peer-state', deviceId],
        queryFn: () => invoke('frog_peer_state', { deviceId }),
        select: (): KnownStatus => 'connected',
      })
    case 'pixel':
      return queryOptions({
        ...poll, queryKey: ['pixel-status', deviceId, address],
        queryFn: () => invoke<{ call: { state: string } }>('pixel_status', { deviceId }),
        select: ({ call }): KnownStatus => {
          if (call.state === 'idle') return 'idle'
          return ['ringing', 'offhook'].includes(call.state) ? 'active' : 'connected'
        },
      })
    case 'bosch_dishwasher':
      return queryOptions({
        ...poll, ...dishwasherQuery(device),
        select: ({ fields }): KnownStatus => {
          const state = typeof fields.operation_state === 'string' ? fields.operation_state : undefined
          if (isDishwasherRunning(state)) return 'active'
          if (fields.power_state === 'Off' || ['Ready', 'Inactive', 'Finished'].includes(state ?? '')) return 'idle'
          return 'connected'
        },
      })
    case 'robot_vacuum':
      return queryOptions({ ...poll, queryKey: ['robot-vacuum', deviceId], queryFn: () => invoke<{ state: string }>('robot_vacuum', { deviceId }), select: ({ state }): KnownStatus => ['cleaning','spot_cleaning','zone_cleaning'].includes(state) ? 'active' : 'idle' })
    case 'tv':
      return queryOptions({
        ...poll, queryKey: ['tv-status', deviceId, address],
        queryFn: () => invoke<KnownStatus>('tv_status', { deviceId }),
        select: (status): KnownStatus => status,
      })
    case 'gate':
      return undefined
  }
}

export function useDeviceStatuses(devices: Device[]) {
  const gateDevices = devices.filter(device => device.type === 'gate')
  const queries = devices.flatMap(device => {
    const options = deviceStatusQuery(device)
    return options ? [{ id: device.id, options }] : []
  })
  const states = useQueries({ queries: queries.map(query => query.options) })
  const gates = useQuery({
    queryKey: gatesKey,
    queryFn: () => intelpark('gates'),
    enabled: gateDevices.length > 0,
    networkMode: 'always',
    staleTime: 60_000,
    refetchInterval: 60_000,
    retry: false,
  })
  const statuses = new Map<string, DeviceStatus>()
  queries.forEach(({ id }, index) => {
    const state = states[index]
    statuses.set(id, state.isError ? 'offline' : state.data ?? 'unknown')
  })
  const listedGates = new Set(gates.data?.map(gate => gate.deviceId))
  for (const { id } of gateDevices) {
    statuses.set(id, gates.isError ? 'offline' : gates.isPending ? 'unknown' : listedGates.has(id) ? 'connected' : 'offline')
  }
  return statuses
}
