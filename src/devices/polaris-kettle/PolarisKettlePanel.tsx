import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import ConfirmAction from '@/components/ConfirmAction'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { NativeSelect, NativeSelectOption } from '@/components/ui/native-select'
import { Slider } from '@/components/ui/slider'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { useMutation, useQuery } from '@tanstack/react-query'
import { invoke } from '@tauri-apps/api/core'
import { Clock, Flame, RefreshCw, Square, Thermometer, Trash2 } from 'lucide-react'
import { useState } from 'react'
import { toast } from 'sonner'
import type { Device } from '../types'
import { kettleQuery, kettleTemperatures, useKettleCommand } from './polaris-kettle'
import TemperatureCurve from './TemperatureCurve'

const settings = [
  ['sound', 'Sound'],
  ['backlight', 'Heating backlight'],
  ['child_lock', 'Child lock'],
  ['night_light', 'Night light'],
] as const

const modes: Record<number, string> = {
  0: 'Idle',
  1: 'Boil',
  2: 'Boil and keep warm',
  3: 'Heat to temperature',
  4: 'Heat and keep warm',
  5: 'IQ boil',
  6: 'Tea ceremony',
}

const presets = [
  ['Baby bottle', 40],
  ['White tea', 65],
  ['Green tea', 80],
  ['Flower tea', 80],
  ['Oolong', 90],
  ['Herbal tea', 90],
  ['Red tea', 90],
  ['Pu-erh', 95],
  ['Instant coffee', 95],
  ['Black tea', 100],
  ['Tea bag', 100],
] as const

const channelsByLength: Record<number, string[]> = {
  1: ['White'],
  2: ['White', 'Red'],
  3: ['Red', 'Green', 'Blue'],
  4: ['Program', 'Red', 'Green', 'Blue'],
}
const hex = (bytes: number[]) => bytes.map(value => value.toString(16).padStart(2, '0')).join('')

function statusBackground(temperature: number, phase: string) {
  const warm = Math.min(1, Math.max(0, (temperature - 20) / 80))
  const hue = 215 - warm * 205
  const strength = phase === 'heating' ? 0.30 : phase === 'holding' ? 0.22 : 0.11
  return `linear-gradient(112deg, hsl(${hue} 90% 50% / ${strength}), hsl(${hue} 85% 50% / ${strength / 4}) 67%, transparent)`
}

function etaLabel(seconds: number | null) {
  if (seconds === null) return 'Measuring heating rate…'
  if (seconds < 5) return 'Finishing…'
  const rounded = Math.round(seconds / 5) * 5
  const minutes = Math.floor(rounded / 60)
  const remainder = rounded % 60
  const duration = [minutes ? `${minutes} min` : '', remainder ? `${remainder} sec` : ''].filter(Boolean).join(' ')
  return `About ${duration} remaining`
}

function NightColor({ channels, disabled, onSave }: {
  channels: number[]; disabled: boolean; onSave: (channels: number[]) => void
}) {
  const [draft, setDraft] = useState<number[] | null>(null)
  const values = draft ?? channels
  const names = channelsByLength[values.length]
  return <form className="space-y-3 border-t border-border pt-4" onSubmit={event => {
    event.preventDefault()
    if (draft) onSave(draft)
  }}>
    {values.length >= 3 && <Label className="flex items-center justify-between gap-3">
      Night-light color
      <Input type="color" className="h-10 w-14 p-1" value={'#' + hex(values.slice(-3))}
        disabled={disabled} onChange={event => {
          const color = event.target.value.slice(1).match(/../g)?.map(value => Number.parseInt(value, 16))
          if (color) setDraft(values.length === 4 ? [values[0], ...color] : color)
        }} />
    </Label>}
    {names.slice(0, values.length < 3 ? names.length : 0).map((name, index) =>
      <Label key={name} className="flex items-center justify-between gap-3">
        {name} brightness
        <Input type="range" min={0} max={255} className="w-36 accent-primary" value={values[index]}
          disabled={disabled} onChange={event => setDraft(values.map((value, i) => i === index ? Number(event.target.value) : value))} />
      </Label>
    )}
    <Button variant="outline" type="submit" disabled={disabled || !draft || hex(draft) === hex(channels)}>
      Save night-light color
    </Button>
  </form>
}

export default function PolarisKettlePanel({ device, onRenamed, onRemove, isRemoving }: {
  device: Device; onRenamed: (device: Device) => void; onRemove: () => void; isRemoving: boolean
}) {
  const [mode, setMode] = useState(3)
  const [target, setTarget] = useState<number | null>(null)
  const [preset, setPreset] = useState('')
  const [nameDraft, setNameDraft] = useState<string | null>(null)
  const [timeline] = useState(() => kettleTemperatures(device.id))
  const name = nameDraft ?? device.name
  const rename = useMutation({
    mutationFn: (nextName: string) => invoke<Device>('rename_device', { deviceId: device.id, name: nextName }),
    onSuccess: updated => {
      onRenamed(updated)
      setNameDraft(null)
      toast.success('Device renamed')
    },
    onError: error => toast.error(String(error)),
  })
  const canRename = name.trim().length > 0 && name.trim() !== device.name && !rename.isPending && !isRemoving
  const command = useKettleCommand(device.id)
  const status = useQuery(kettleQuery(device.id))
  const state = status.data
  const disabled = command.isPending || status.isError
  const canSetTemperature = mode === 3 || mode === 4
  const deviceTarget = Math.round((state?.target ?? 80) / 5) * 5
  const selectedTarget = target ?? (deviceTarget >= 30 && deviceTarget <= 100 ? deviceTarget : 80)
  const background = state?.temperature != null && !state.error && !status.isError
    ? statusBackground(state.temperature, state.phase)
    : undefined
  const historyTime = Math.max(status.dataUpdatedAt, status.errorUpdatedAt, timeline.samples.at(-1)?.[0] ?? 0)

  return <Tabs defaultValue="controls" className="gap-3">
    <TabsList aria-label="Kettle sections" className="grid h-11 w-full grid-cols-2">
      <TabsTrigger value="controls">Controls</TabsTrigger>
      <TabsTrigger value="settings">Settings</TabsTrigger>
    </TabsList>
    <TabsContent value="controls" className="space-y-4">
      <Card className="gap-4 p-5" style={{ backgroundImage: background }}>
        <div className="flex items-start justify-between gap-3">
          <div>
            <p className="text-sm font-semibold">{state?.model ?? device.name}</p>
            {state?.firmware && <p className="text-xs text-muted-foreground">Firmware {state.firmware}</p>}
          </div>
          <Button size="icon" variant="outline" title="Refresh kettle status" aria-label="Refresh kettle status"
            disabled={status.isFetching || command.isPending} onClick={() => void status.refetch()}><RefreshCw /></Button>
        </div>
        {status.isPending && <p role="status" className="text-sm text-muted-foreground">Connecting over Wi-Fi…</p>}
        {status.isError && <p role="status" className="text-sm text-destructive">{String(status.error)}</p>}
        {state && <div className={status.isError ? 'opacity-50' : undefined}>
          <div className="flex items-center gap-2"><Thermometer size={19} />
            <span className="text-3xl font-semibold tabular-nums">
              {state.temperature === null ? '—' : `${Number(state.temperature.toFixed(1))} °C`}
            </span>
          </div>
          <p className="mt-1 text-sm text-muted-foreground">
            {state.phase === 'holding' ? 'Keeping warm'
              : state.mode === null ? 'Waiting for mode' : (modes[state.mode] ?? `Mode ${state.mode}`)}
            {state.target !== null && state.target > 0 && ` · Target ${state.target} °C`}
            {state.weight !== null && ` · ${state.weight} g`}
          </p>
          {!!state.error && <p className="mt-1 text-sm text-destructive" role="status">Kettle error {state.error}</p>}
          {state.phase === 'heating' && !status.isError && <p className="mt-3 flex items-center gap-2 text-sm font-medium">
            <Clock size={16} aria-hidden="true" />{etaLabel(state.etaSeconds)}
          </p>}
        </div>}
        {timeline.samples.length > 0 && <TemperatureCurve samples={timeline.samples} now={historyTime} />}
      </Card>

      {state &&
        <Card className="gap-4 p-5">
          <fieldset className="min-w-0">
            <legend className="mb-2 text-sm font-medium">Heating mode</legend>
            <div className="grid grid-cols-2 gap-2">
              {state.modes.filter(value => value !== 0).map(value =>
                <Button key={value} variant={mode === value ? 'default' : 'outline'}
                  className="h-auto min-h-11 whitespace-normal px-2 text-center" aria-pressed={mode === value}
                  disabled={disabled} onClick={() => setMode(value)}>{modes[value]}</Button>)}
            </div>
          </fieldset>
          {canSetTemperature && <div className="grid gap-4">
            <div className="grid gap-2">
              <div className="flex items-center justify-between gap-2">
                <span className="text-sm font-medium">Target temperature</span>
                <span className="text-sm font-semibold tabular-nums">{selectedTarget} °C</span>
              </div>
              <Slider min={30} max={100} step={5} value={[selectedTarget]} disabled={disabled}
                aria-label="Target temperature in degrees Celsius"
                onValueChange={([value]) => {
                  if (value === undefined) return
                  setTarget(value)
                  setPreset('')
                }} />
              <div className="flex justify-between text-xs text-muted-foreground" aria-hidden="true">
                <span>30 °C</span><span>100 °C</span>
              </div>
            </div>
            <Label className="grid gap-2">
              Drink preset
              <NativeSelect className="w-full" value={preset} disabled={disabled} onChange={event => {
                const name = event.target.value
                setPreset(name)
                setTarget(presets.find(([label]) => label === name)?.[1] ?? null)
              }}>
                <NativeSelectOption value="">Custom temperature</NativeSelectOption>
                {presets.map(([label, value]) => <NativeSelectOption key={label} value={label}>
                  {label} · {value} °C
                </NativeSelectOption>)}
              </NativeSelect>
            </Label>
          </div>}
          <div className="grid grid-cols-2 gap-3">
            <Button size="lg" disabled={disabled} onClick={() => command.mutate({ type: 'start', mode, target: selectedTarget })}>
              <Flame /> Start
            </Button>
            <Button size="lg" variant="outline" disabled={command.isPending}
              onClick={() => command.mutate({ type: 'stop' })}><Square /> Stop</Button>
          </div>
        </Card>}
    </TabsContent>

    <TabsContent value="settings" className="space-y-4">
      <Card className="gap-0 p-5">
        <form className="grid gap-2" onSubmit={event => {
          event.preventDefault()
          if (canRename) rename.mutate(name.trim())
        }}>
          <Label htmlFor="kettle-device-name" className="text-xs font-medium">Device name</Label>
          <div className="flex gap-2">
            <Input id="kettle-device-name" className="min-w-0 flex-1 text-sm" value={name}
              disabled={rename.isPending || isRemoving} onChange={event => setNameDraft(event.target.value)} />
            <Button type="submit" variant="outline" className="px-3 text-sm" disabled={!canRename}>Rename</Button>
          </div>
        </form>
      </Card>
      {status.isPending && <p role="status" className="text-sm text-muted-foreground">Connecting over Wi-Fi…</p>}
      {status.isError && <p role="status" className="text-sm text-destructive">{String(status.error)}</p>}
      {state && (settings.some(([type]) => state[type] !== null) || state.night_color) && <Card className="gap-3 p-5">
        {settings.map(([type, label]) => {
          const enabled = state[type]
          return enabled === null ? null : <Button key={type} role="switch" aria-checked={enabled}
            variant="outline" className="w-full justify-between" disabled={disabled}
            onClick={() => command.mutate({ type, enabled: !enabled })}>
            {label}<span className="text-xs text-muted-foreground">{enabled ? 'On' : 'Off'}</span>
          </Button>
        })}
        {state.night_color && <NightColor key={hex(state.night_color)} channels={state.night_color} disabled={disabled}
          onSave={channels => command.mutate({ type: 'night_color', channels })} />}
      </Card>}
      <div className="flex justify-end">
        <ConfirmAction title="Remove device?" label="Remove device" destructive
          description={`Remove ${device.name} from Frog.`} onConfirm={onRemove}>
          <Button variant="outline" className="text-destructive" disabled={isRemoving || rename.isPending}><Trash2 /> Remove device</Button>
        </ConfirmAction>
      </div>
    </TabsContent>
  </Tabs>
}
