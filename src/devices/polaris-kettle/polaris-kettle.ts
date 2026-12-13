import { queryOptions, useMutation, useQueryClient } from '@tanstack/react-query'
import { invoke } from '@tauri-apps/api/core'
import { toast } from 'sonner'
import { HeatingHistory, type HeatingProgress, type HeatingReading } from './heating-history'
import { TemperatureHistory } from './temperature-history'

export type KettleState = HeatingReading & {
  model: string
  firmware: string
  modes: number[]
  sound: boolean | null
  backlight: boolean | null
  child_lock: boolean | null
  night_light: boolean | null
  night_color: number[] | null
  weight: number | null
}

type KettleStatus = KettleState & HeatingProgress
export const kettleTargetMin = 30
export const kettleTargetMax = 100
export const kettleTargetStep = 5
export const defaultKettleQuickTemperatures: [number, number, number] = [70, 80, 100]

export function kettleStatusBackground(state: KettleStatus | undefined, isError: boolean) {
  if (state?.temperature == null || state.error || isError) return undefined

  const warm = Math.min(1, Math.max(0, (state.temperature - 20) / 80))
  const hue = 215 - warm * 205
  const strength = state.phase === 'heating' ? 0.30 : state.phase === 'holding' ? 0.22 : 0.11
  return `linear-gradient(112deg, hsl(${hue} 90% 50% / ${strength}), hsl(${hue} 85% 50% / ${strength / 4}) 67%, transparent)`
}

type KettleAction =
  | { type: 'start'; mode: number; target: number }
  | { type: 'stop' }
  | { type: 'sound' | 'backlight' | 'child_lock' | 'night_light'; enabled: boolean }
  | { type: 'night_color'; channels: number[] }

const histories = new Map<string, { heating: HeatingHistory; temperatures: TemperatureHistory }>()

function historyFor(deviceId: string) {
  const existing = histories.get(deviceId)
  if (existing) return existing
  let storage: Storage | undefined
  try { storage = window.localStorage } catch { /* retain history in memory */ }
  const history = {
    heating: new HeatingHistory(`frog.kettle-heating.v1.${deviceId}`, storage),
    temperatures: new TemperatureHistory(`frog.kettle-temperatures.v1.${deviceId}`, storage),
  }
  if (histories.size === 0) {
    const flush = () => histories.forEach(item => item.temperatures.flush())
    window.addEventListener('pagehide', flush)
    document.addEventListener('visibilitychange', () => {
      if (document.visibilityState === 'hidden') flush()
    })
  }
  histories.set(deviceId, history)
  return history
}

export const kettleTemperatures = (deviceId: string) => historyFor(deviceId).temperatures
export const kettleCommandKey = (deviceId: string) => ['polaris-kettle-command', deviceId]

async function readKettle(deviceId: string, signal?: AbortSignal, action?: KettleAction): Promise<KettleStatus> {
  const history = historyFor(deviceId)
  try {
    const state = await invoke<KettleState>('polaris_kettle', { deviceId, action })
    signal?.throwIfAborted()
    if (action?.type === 'stop') history.heating.interrupt()
    history.temperatures.record(Date.now(), state.temperature)
    return { ...state, ...history.heating.observe(state, performance.now() / 1000) }
  } catch (error) {
    if (!signal?.aborted) {
      history.heating.interrupt()
      history.temperatures.breakLine()
    }
    throw error
  }
}

export function kettleQuery(deviceId: string) {
  return queryOptions({
    queryKey: ['polaris-kettle', deviceId],
    queryFn: ({ signal }) => readKettle(deviceId, signal),
    staleTime: 1500,
    retry: false,
  })
}

export function useKettleCommand(deviceId: string) {
  const queryClient = useQueryClient()
  const { queryKey } = kettleQuery(deviceId)
  return useMutation({
    mutationKey: kettleCommandKey(deviceId),
    onMutate: () => queryClient.cancelQueries({ queryKey }),
    mutationFn: (action: KettleAction) => readKettle(deviceId, undefined, action),
    onSuccess: state => queryClient.setQueryData(queryKey, state),
    onError: error => {
      toast.error(String(error))
      void queryClient.invalidateQueries({ queryKey })
    },
  })
}
