import LampControlsCard from './LampControlsCard'
import { activeLampRgb, confirmedLampState, type LampCommand, type LampState } from './lampState'
import { useMutation, useQueries, useQueryClient } from '@tanstack/react-query'
import { invoke } from '@tauri-apps/api/core'
import { useState } from 'react'
import { toast } from 'sonner'

type Lamp = { id: string; name: string }

const message = (error: unknown) => error instanceof Error ? error.message : String(error)

export default function GlobalLightControls({ lamps }: { lamps: Lamp[] }) {
  const queryClient = useQueryClient()
  const [brightnessDraft, setBrightnessDraft] = useState<number | null>(null)
  const [temperatureDraft, setTemperatureDraft] = useState<number | null>(null)
  const states = useQueries({ queries: lamps.map(lamp => ({
    queryKey: ['lamp-state', lamp.id],
    queryFn: () => invoke<LampState>('get_lamp_state', { deviceId: lamp.id }),
    refetchInterval: 10000,
  })) })
  const available = states.flatMap(state => state.data ? [state.data] : [])
  const active = available.filter(state => state.power)
  const onCount = active.length
  const allOn = available.length === lamps.length && onCount === lamps.length
  const average = (values: number[], fallback: number) => values.length
    ? Math.round(values.reduce((sum, value) => sum + value, 0) / values.length)
    : fallback
  const brightness = brightnessDraft ?? average(available.map(state => state.brightness), 100)
  const temperature = temperatureDraft ?? average(available.flatMap(state => state.temperature ?? []), 1700)
  const rgb = available.find(state => state.rgb !== null)?.rgb ?? null
  const light = onCount ? {
    rgb: temperatureDraft === null ? active.map(activeLampRgb).find(color => color !== null) ?? null : null,
    brightness: brightnessDraft ?? average(active.map(state => state.brightness), brightness),
    temperature: temperatureDraft ?? average(active.flatMap(state => state.temperature ?? []), temperature),
  } : null

  const action = useMutation({
    mutationFn: async (command: LampCommand) => {
      const results = await Promise.allSettled(lamps.map(async lamp => {
        const queryKey = ['lamp-state', lamp.id]
        const data = await invoke<LampState>(command.name, { deviceId: lamp.id, ...command.args })
        await queryClient.cancelQueries({ queryKey })
        queryClient.setQueryData(queryKey, confirmedLampState(data, command))
      }))
      const failures = results.flatMap((result, index) => {
        if (result.status === 'fulfilled') return []
        const lamp = lamps[index]
        void queryClient.invalidateQueries({ queryKey: ['lamp-state', lamp.id] })
        return [`${lamp.name}: ${message(result.reason)}`]
      })
      if (failures.length) throw new Error(failures.join('; '))
    },
    onSuccess: () => toast.success(`Updated ${lamps.length} ${lamps.length === 1 ? 'lamp' : 'lamps'}`),
    onError: error => toast.error(message(error)),
    onSettled: () => {
      setBrightnessDraft(null)
      setTemperatureDraft(null)
    },
  })
  const disabled = lamps.length === 0

  const unavailable = lamps.length - available.length
  const status = `${lamps.length} ${lamps.length === 1 ? 'lamp' : 'lamps'} · ${onCount} on${unavailable ? ` · ${unavailable} unavailable` : ''}`

  return <LampControlsCard title="All lights" status={status} group showColor
    power={allOn} powerDisabled={disabled} disabled={disabled} saving={action.isPending}
    brightness={brightness} temperature={temperature} rgb={rgb} light={light}
    onBrightnessChange={setBrightnessDraft} onTemperatureChange={setTemperatureDraft}
    onCommand={action.mutate} />
}
