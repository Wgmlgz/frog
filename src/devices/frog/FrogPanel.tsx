import ConfirmAction from '@/components/ConfirmAction'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { useIsMutating, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { invoke } from '@/lib/frog-api'
import { Battery, BatteryCharging, Moon, Power, RotateCw, Trash2, Zap } from 'lucide-react'
import { useState } from 'react'
import type { Device } from '../types'
import FrogSettings, { type FrogConnection } from './FrogSettings'

const actions = [
  { id: 'sleep', label: 'Sleep', icon: Moon, description: 'The computer will suspend and active connections may drop.' },
  { id: 'restart', label: 'Restart', icon: RotateCw, description: 'The computer will reboot. Save any open work first.' },
  { id: 'shutdown', label: 'Shut down', icon: Power, description: 'The computer will turn off. Save any open work first.' },
] as const

type PowerAction = typeof actions[number]['id'] | 'wake'
type PowerResult = 'wake_sent' | 'accepted' | 'unconfirmed'
type FrogStatus = {
  local: boolean
  can_wake: boolean
  os: string
  actions: PowerAction[]
  battery?: { percent: number; charging?: boolean }
}
const operatingSystems: Record<string, string> = { windows: 'Windows', macos: 'macOS', linux: 'Linux', android: 'Android', ios: 'iOS' }

export default function FrogPanel({ device, onUpdated, onRemove, isRemoving }: {
  device: Device
  onUpdated: () => void
  onRemove: () => void
  isRemoving: boolean
}) {
  const [section, setSection] = useState('controls')
  const [feedback, setFeedback] = useState<{ text: string; error?: boolean }>()
  const queryClient = useQueryClient()
  const settingsKey = ['frog-settings', device.id] as const
  const statusKey = ['frog-peer-state', device.id] as const
  const settings = useQuery({
    queryKey: settingsKey,
    queryFn: () => invoke<FrogConnection>('get_frog_settings', { deviceId: device.id }),
  })
  const status = useQuery({
    queryKey: statusKey,
    queryFn: () => invoke<FrogStatus>('frog_peer_state', { deviceId: device.id }),
    retry: false,
    refetchInterval: section === 'controls' ? 10000 : false,
  })
  const power = useMutation({
    mutationFn: (action: PowerAction) => invoke<PowerResult>('frog_peer_power', { deviceId: device.id, action }),
    onMutate: () => setFeedback(undefined),
    onSuccess: result => {
      setFeedback({ text: result === 'wake_sent' ? 'Wake packet sent. Give the computer time to start.'
        : result === 'accepted' ? 'Power command accepted.'
          : 'Command sent. Check the device state before trying again.' })
      void queryClient.invalidateQueries({ queryKey: statusKey })
    },
    onError: error => setFeedback({ text: String(error), error: true }),
  })
  const saving = useIsMutating({ mutationKey: ['save-frog', device.id], exact: true }) > 0
  const busy = power.isPending || isRemoving || saving
  const online = !status.isError && status.data
  const battery = online ? online.battery : undefined
  const BatteryIcon = battery?.charging ? BatteryCharging : Battery
  const canWake = status.data ? status.data.can_wake : !!settings.data?.mac
  const availableActions = online ? actions.filter(action => online.actions.includes(action.id)) : []

  return <Tabs value={section} onValueChange={setSection} className="gap-3">
    <TabsList aria-label="Frog device sections" className="grid h-11 w-full grid-cols-2">
      <TabsTrigger value="controls">Status</TabsTrigger>
      <TabsTrigger value="settings">Settings</TabsTrigger>
    </TabsList>
    <TabsContent value="controls" className="space-y-3">
      <Card className="gap-4 p-5">
        {status.isPending ? <p role="status" className="text-sm text-muted-foreground">Connecting to Frog…</p>
          : status.isError ? <div>
            <h2 className="font-semibold">Frog unavailable</h2>
            <p role="alert" className="break-words text-sm text-destructive">{String(status.error)}</p>
          </div> : online && <div>
            <h2 className="font-semibold">{online.local ? 'This device' : 'Online'}</h2>
            <p className="text-sm text-muted-foreground">{operatingSystems[online.os] ?? online.os}</p>
          </div>}
        {battery && <div className="flex items-center gap-3 border-t pt-4">
          <BatteryIcon aria-hidden="true" />
          <div><p className="font-medium">Battery {battery.percent}%</p>
            {battery.charging && <p className="text-sm text-muted-foreground">Charging</p>}
          </div>
        </div>}
        {(canWake || availableActions.length > 0) && <div className="grid grid-cols-2 gap-2">
          {canWake && <Button size="lg" disabled={busy} onClick={() => power.mutate('wake')}>
            <Zap />{power.isPending && power.variables === 'wake' ? 'Sending…' : 'Wake'}
          </Button>}
          {availableActions.map(({ id, label, icon: Icon, description }) =>
            <ConfirmAction key={id} title={`${label} ${device.name}?`} label={label}
              description={description} destructive={id === 'shutdown'} onConfirm={() => power.mutate(id)}>
              <Button variant="outline" size="lg" disabled={busy}>
                <Icon />{power.isPending && power.variables === id ? 'Sending…' : label}
              </Button>
            </ConfirmAction>
          )}
        </div>}
        <Button variant="outline" className="w-fit" disabled={busy || status.isFetching} onClick={() => void status.refetch()}>
          {status.isFetching ? 'Checking…' : 'Refresh status'}
        </Button>
        {feedback && <p role={feedback.error ? 'alert' : 'status'}
          className={`break-words text-sm ${feedback.error ? 'text-destructive' : 'text-muted-foreground'}`}>{feedback.text}</p>}
      </Card>
    </TabsContent>
    <TabsContent value="settings" className="space-y-3">
      {settings.isPending && <p role="status" className="text-sm text-muted-foreground">Loading Frog settings…</p>}
      {settings.isError && <p role="alert" className="text-sm text-destructive">{String(settings.error)}</p>}
      {settings.data && <FrogSettings device={device} settings={settings.data} disabled={busy}
        onCancel={() => setSection('controls')} onSaved={() => {
          void queryClient.invalidateQueries({ queryKey: settingsKey })
          void queryClient.invalidateQueries({ queryKey: statusKey })
          onUpdated()
          setFeedback(undefined)
          setSection('controls')
        }} />}
      <ConfirmAction title={`Remove ${device.name}?`} description="This removes the Frog entry and its saved API token."
        label="Remove device" destructive onConfirm={onRemove}>
        <Button variant="outline" className="text-destructive" disabled={busy}><Trash2 /> Remove device</Button>
      </ConfirmAction>
    </TabsContent>
  </Tabs>
}
