import ConfirmAction from '@/components/ConfirmAction'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import LampSlider from './LampSlider'
import { Card } from '@/components/ui/card'
import { Label } from '@/components/ui/label'
import { Input } from '@/components/ui/input'
import { Button } from '@/components/ui/button'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { invoke } from '@tauri-apps/api/core'
import { Power, RefreshCw, Trash2 } from 'lucide-react'
import { useState } from 'react'
import { toast } from 'sonner'

type LampConfig = { name: string; ip: string; device_id: number; has_token: boolean; is_color: boolean }
type LampState = { power: boolean; brightness: number; temperature: number; rgb: number | null }
type LampCommand =
  | { name: 'set_lamp_power'; args: { on: boolean } }
  | { name: 'set_lamp_brightness'; args: { brightness: number } }
  | { name: 'set_lamp_temperature'; args: { temperature: number } }
  | { name: 'set_lamp_rgb'; args: { rgb: number } }

const message = (error: unknown) => error instanceof Error ? error.message : String(error)

function LampSettings({ deviceId, config, onSaved, onRenamed }: {
  deviceId: string; config: LampConfig; onSaved: () => void; onRenamed: () => void
}) {
  const [name, setName] = useState(config.name)
  const [ip, setIp] = useState(config.ip)
  const [lampDeviceId, setLampDeviceId] = useState(String(config.device_id || ''))
  const [token, setToken] = useState('')
  const save = useMutation({
    mutationFn: () => invoke<LampConfig>('save_lamp_config', { deviceId, config: { name, ip, device_id: Number(lampDeviceId), token } }),
    onSuccess: () => { setToken(''); toast.success('Lamp settings saved'); onSaved() },
    onError: error => toast.error(message(error)),
  })
  const rename = useMutation({
    mutationFn: () => invoke<LampConfig>('save_lamp_config', {
      deviceId, config: { name: name.trim(), ip: config.ip, device_id: config.device_id, token: '' },
    }),
    onSuccess: () => { toast.success('Device renamed'); onRenamed() },
    onError: error => toast.error(message(error)),
  })

  return <Card className="gap-0 space-y-4 p-5">
    <Label className="grid gap-2">
      <span className="text-xs font-medium">Device name</span>
      <div className="flex gap-2">
        <Input className="min-w-0 flex-1 text-sm" value={name} onChange={event => setName(event.target.value)} />
        <Button variant="outline" className="px-3 text-sm" disabled={rename.isPending || !name.trim() || name.trim() === config.name}
          onClick={() => rename.mutate()}>Rename</Button>
      </div>
    </Label>
    <Label className="grid gap-2">
      <span className="text-xs font-medium">IP address</span>
      <Input className="font-mono text-sm" value={ip} onChange={event => setIp(event.target.value)} />
    </Label>
    <Label className="grid gap-2">
      <span className="text-xs font-medium">Xiaomi device ID</span>
      <Input className="font-mono text-sm" inputMode="numeric" value={lampDeviceId}
        onChange={event => setLampDeviceId(event.target.value)} />
    </Label>
    <Label className="grid gap-2">
      <span className="text-xs font-medium">Device token</span>
      <Input className="font-mono text-sm" type="password" autoComplete="off" value={token}
        placeholder={config.has_token ? 'Saved — leave blank to keep it' : '32 hexadecimal characters'}
        onChange={event => setToken(event.target.value)} />
    </Label>
    <Button size="lg" className="w-full" disabled={save.isPending}
      onClick={() => save.mutate()}>Save lamp settings</Button>
    <p className="text-xs leading-5 text-muted-foreground">
      The token is stored in Frog’s config and included when you export it.
    </p>
  </Card>
}

export default function BedsideLampPanel({ deviceId, onUpdated, onRemove, isRemoving }: {
  deviceId: string; onUpdated: () => void; onRemove: () => void; isRemoving: boolean
}) {
  const queryClient = useQueryClient()
  const [tab, setTab] = useState<'controls' | 'settings'>('controls')
  const [brightnessDraft, setBrightnessDraft] = useState<number | null>(null)
  const [temperatureDraft, setTemperatureDraft] = useState<number | null>(null)
  const config = useQuery({ queryKey: ['lamp-config', deviceId], queryFn: () => invoke<LampConfig>('get_lamp_config', { deviceId }) })
  const state = useQuery({
    queryKey: ['lamp-state', deviceId], queryFn: () => invoke<LampState>('get_lamp_state', { deviceId }),
    enabled: config.data?.has_token === true, refetchInterval: 10000,
  })
  const action = useMutation({
    mutationFn: (command: LampCommand) => invoke<LampState>(command.name, { deviceId, ...command.args }),
    onSuccess: data => {
      queryClient.setQueryData(['lamp-state', deviceId], data)
      setBrightnessDraft(null)
      setTemperatureDraft(null)
    },
    onError: error => toast.error(message(error)),
  })
  const run = (command: LampCommand) => action.mutate(command)
  const brightness = brightnessDraft ?? state.data?.brightness ?? 100
  const temperature = temperatureDraft ?? state.data?.temperature ?? 1700
  const color = `#${(state.data?.rgb ?? 0xffffff).toString(16).padStart(6, '0')}`

  return <Tabs value={tab} onValueChange={value => setTab(value as typeof tab)} className="gap-3">
    <TabsList aria-label="Lamp sections" className="grid h-11 w-full grid-cols-2">
      <TabsTrigger value="controls">Controls</TabsTrigger>
      <TabsTrigger value="settings">Settings</TabsTrigger>
    </TabsList>
    <TabsContent value="controls">
      <Card className="gap-0 p-4">
        {!config.data?.has_token && !config.isLoading && <p className="mb-4 text-sm text-muted-foreground">
          Add the lamp’s local device token in Settings to connect.
        </p>}
        {config.error && <p className="mb-4 text-sm text-destructive">{message(config.error)}</p>}
        {state.error && <p className="mb-4 text-sm text-destructive">{message(state.error)}</p>}

        <div className="mb-4 flex items-center justify-between rounded-lg bg-muted px-3 py-2">
          <div>
            <p className="text-sm font-medium">Power</p>
            <p className="text-xs text-muted-foreground">{state.data ? state.data.power ? 'On' : 'Off' : 'Unavailable'}</p>
          </div>
          <Button variant={state.data?.power ? 'default' : 'outline'} size="icon-lg" aria-pressed={state.data?.power} aria-label={state.data?.power ? 'Turn lamp off' : 'Turn lamp on'}
            disabled={!state.data || action.isPending}
            onClick={() => run({ name: 'set_lamp_power', args: { on: !state.data!.power } })}><Power size={19} /></Button>
        </div>

        <div className="grid gap-3 @min-[38rem]:grid-cols-2 @min-[38rem]:gap-x-6 @min-[38rem]:gap-y-4">
          <div>
            <div className="mb-1 flex items-center justify-between text-sm"><span>Brightness</span><span className="font-mono">{brightness}%</span></div>
            <LampSlider aria-label="Lamp brightness" tone="brightness" min={1} max={100} value={[brightness]} disabled={!state.data?.power || action.isPending}
              onValueChange={([value]) => setBrightnessDraft(value)}
            onValueCommit={([value]) => run({ name: 'set_lamp_brightness', args: { brightness: value } })} />
          </div>
          <div>
            <div className="mb-1 flex items-center justify-between text-sm"><span>Color temperature</span><span className="font-mono">{temperature} K</span></div>
            <LampSlider aria-label="Lamp color temperature" tone="temperature" min={1700} max={6500} step={100} value={[temperature]} disabled={!state.data?.power || action.isPending}
              onValueChange={([value]) => setTemperatureDraft(value)}
            onValueCommit={([value]) => run({ name: 'set_lamp_temperature', args: { temperature: value } })} />
          </div>
          {config.data?.is_color && <div className="col-span-full flex items-center justify-between gap-4">
            <span className="text-sm">Color</span>
            <Input className="w-12 cursor-pointer p-1" aria-label="Lamp color" type="color" value={color} disabled={!state.data?.power || action.isPending}
              onChange={event => run({ name: 'set_lamp_rgb', args: { rgb: Number.parseInt(event.target.value.slice(1), 16) } })} />
          </div>}
        </div>
      </Card>
    </TabsContent>
    <TabsContent value="settings">
      {config.data && <>
        <LampSettings deviceId={deviceId} config={config.data} onSaved={() => {
          void queryClient.invalidateQueries({ queryKey: ['lamp-config', deviceId] })
          void queryClient.invalidateQueries({ queryKey: ['lamp-state', deviceId] })
          onUpdated()
          setTab('controls')
        }} onRenamed={() => {
          void queryClient.invalidateQueries({ queryKey: ['lamp-config', deviceId] })
          onUpdated()
        }} />
      </>}
      <div className="mt-3 flex flex-wrap items-center justify-end gap-2">
        <Button variant="outline" className="flex items-center gap-2 px-3 py-2 text-xs"
          onClick={() => void state.refetch()} disabled={!config.data?.has_token || state.isFetching}>
          <RefreshCw size={15} /> Refresh lamp
        </Button>
        <ConfirmAction title="Remove device?" label="Remove device" destructive
          description={`Remove ${config.data?.name ?? 'this lamp'} from Frog.`} onConfirm={onRemove}>
          <Button variant="outline" className="text-destructive" disabled={isRemoving}><Trash2 /> Remove device</Button>
        </ConfirmAction>
      </div>
    </TabsContent>
  </Tabs>
}
