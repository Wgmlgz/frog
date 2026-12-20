import RemoveDeviceButton from '../RemoveDeviceButton'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import LampControlsCard from './LampControlsCard'
import { activeLampRgb, confirmedLampState, type LampCommand, type LampState } from './lampState'
import { Card } from '@/components/ui/card'
import { Label } from '@/components/ui/label'
import { Input } from '@/components/ui/input'
import { Button } from '@/components/ui/button'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { invoke } from '@/lib/frog-api'
import { RefreshCw } from 'lucide-react'
import { useState } from 'react'
import { toast } from 'sonner'

type LampConfig = { name: string; ip: string; device_id: number; has_token: boolean; is_color: boolean }

const message = (error: unknown) => error instanceof Error ? error.message : String(error)

function LampSettings({ deviceId, config, onSaved, onRenamed }: {
  deviceId: string; config: LampConfig; onSaved: () => void; onRenamed: () => void
}) {
  const [nameDraft, setName] = useState<string>()
  const [ipDraft, setIp] = useState<string>()
  const [idDraft, setLampDeviceId] = useState<string>()
  const name = nameDraft ?? config.name
  const ip = ipDraft ?? config.ip
  const lampDeviceId = idDraft ?? String(config.device_id || '')
  const [token, setToken] = useState('')
  const save = useMutation({
    mutationFn: () => invoke<LampConfig>('save_lamp_config', {
      deviceId, config: { name: nameDraft, ip: ipDraft, device_id: idDraft === undefined ? undefined : Number(idDraft), token },
    }),
    onSuccess: () => {
      setName(undefined); setIp(undefined); setLampDeviceId(undefined); setToken('')
      toast.success('Lamp settings saved'); onSaved()
    },
    onError: error => toast.error(message(error)),
  })
  const rename = useMutation({
    mutationFn: () => invoke<LampConfig>('save_lamp_config', {
      deviceId, config: { name: name.trim() },
    }),
    onSuccess: () => { setName(undefined); toast.success('Device renamed'); onRenamed() },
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
  const stateKey = ['lamp-state', deviceId]
  const config = useQuery({ queryKey: ['lamp-config', deviceId], queryFn: () => invoke<LampConfig>('get_lamp_config', { deviceId }) })
  const state = useQuery({
    queryKey: stateKey, queryFn: () => invoke<LampState>('get_lamp_state', { deviceId }),
    enabled: config.data?.has_token === true, refetchInterval: 10000,
  })
  const action = useMutation({
    mutationFn: (command: LampCommand) => invoke<LampState>(command.name, { deviceId, ...command.args }),
    onSuccess: async (data, command) => {
      await queryClient.cancelQueries({ queryKey: stateKey })
      queryClient.setQueryData(stateKey, confirmedLampState(data, command))
    },
    onError: error => toast.error(message(error)),
    onSettled: () => {
      setBrightnessDraft(null)
      setTemperatureDraft(null)
    },
  })
  const brightness = brightnessDraft ?? state.data?.brightness ?? 100
  const temperature = temperatureDraft ?? state.data?.temperature ?? 1700
  const power = state.data?.power ?? false
  const light = power
    ? { brightness, temperature, rgb: temperatureDraft === null ? activeLampRgb(state.data) : null }
    : null
  const status = state.data ? power ? 'On' : 'Off' : 'Unavailable'

  return <Tabs value={tab} onValueChange={value => setTab(value as typeof tab)} className="gap-3">
    <TabsList aria-label="Lamp sections" className="grid h-11 w-full grid-cols-2">
      <TabsTrigger value="controls">Controls</TabsTrigger>
      <TabsTrigger value="settings">Settings</TabsTrigger>
    </TabsList>
    <TabsContent value="controls">
      <LampControlsCard title="Lamp controls" status={status} power={power}
        powerDisabled={!state.data} disabled={!power} saving={action.isPending}
        brightness={brightness} temperature={temperature} rgb={state.data?.rgb ?? null} light={light}
        showColor={config.data?.is_color === true}
        onBrightnessChange={setBrightnessDraft} onTemperatureChange={setTemperatureDraft}
        onCommand={action.mutate}>
        {!config.data?.has_token && !config.isLoading && <p className="text-sm text-muted-foreground">
          Add the lamp’s local device token in Settings to connect.
        </p>}
        {config.error && <p className="text-sm text-destructive">{message(config.error)}</p>}
        {state.error && <p className="text-sm text-destructive">{message(state.error)}</p>}
      </LampControlsCard>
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
        <RemoveDeviceButton description={`Remove ${config.data?.name ?? 'this lamp'} from Frog.`}
          disabled={isRemoving} onRemove={onRemove} />
      </div>
    </TabsContent>
  </Tabs>
}
