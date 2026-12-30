import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { invoke } from '@/lib/frog-api'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import RemoveDeviceButton from '../RemoveDeviceButton'
import type { Device } from '../types'

type Settings = { host: string; port: number; topic: string }
type Reading = { timestamp: number; temperature_c: number; humidity_percent: number; co2_ppm: number }
type Status = { connected: boolean; reading: Reading | null }

export function QingpingSetup({ device, settings, onSaved, onCancel }: {
  device?: Device
  settings?: Settings
  onSaved: (device: Device) => void
  onCancel?: () => void
}) {
  const cache = useQueryClient()
  const [name, setName] = useState(device?.name ?? 'Qingping CO₂ monitor')
  const [host, setHost] = useState(settings?.host ?? '')
  const [port, setPort] = useState(String(settings?.port ?? 1883))
  const [topic, setTopic] = useState(settings?.topic ?? '')
  const save = useMutation({
    mutationFn: () => invoke<Device>('save_qingping', { deviceId: device?.id, name,
      settings: { host, port: Number(port), topic } }),
    onSuccess: saved => {
      void cache.invalidateQueries({ queryKey: ['qingping-settings', saved.id] })
      onSaved(saved)
    },
  })

  return <Card className="p-5">
    <form className="space-y-4" onSubmit={event => { event.preventDefault(); save.mutate() }}>
      <Label className="grid gap-2">Name<Input required maxLength={80} value={name} onChange={event => setName(event.target.value)} /></Label>
      <Label className="grid gap-2">MQTT broker<Input required value={host} placeholder="192.168.1.2" onChange={event => setHost(event.target.value)} /></Label>
      <Label className="grid gap-2">MQTT port<Input required type="number" min={1} max={65535} value={port} onChange={event => setPort(event.target.value)} /></Label>
      <Label className="grid gap-2">Upload topic<Input required spellCheck={false} value={topic} onChange={event => setTopic(event.target.value)} /></Label>
      {save.error && <p role="alert" className="text-sm text-destructive">{String(save.error)}</p>}
      <div className="flex gap-2">
        {onCancel && <Button type="button" variant="outline" onClick={onCancel}>Back</Button>}
        <Button disabled={save.isPending}>{save.isPending ? 'Saving…' : device ? 'Save settings' : 'Add monitor'}</Button>
      </div>
    </form>
  </Card>
}

export default function QingpingPanel({ device, onUpdated, onRemove, isRemoving }: {
  device: Device; onUpdated: () => void; onRemove: () => void; isRemoving: boolean
}) {
  const status = useQuery({ queryKey: ['qingping-status', device.id], refetchInterval: 2000,
    queryFn: () => invoke<Status>('qingping_status', { deviceId: device.id }) })
  const settings = useQuery({ queryKey: ['qingping-settings', device.id],
    queryFn: () => invoke<Settings>('qingping_settings', { deviceId: device.id }) })
  const reading = status.data?.reading
  return <Tabs defaultValue="status" className="gap-3">
    <TabsList className="grid h-11 w-full grid-cols-2">
      <TabsTrigger value="status">Status</TabsTrigger>
      <TabsTrigger value="settings">Settings</TabsTrigger>
    </TabsList>
    <TabsContent value="status" className="space-y-3">
      <p className="text-sm text-muted-foreground" role="status">
        {status.isError ? String(status.error) : status.data?.connected
          ? reading ? 'Connected to MQTT broker' : 'Connected to MQTT broker. Waiting for the first reading…'
          : 'Connecting to MQTT broker…'}
      </p>
      {reading && <>
        <div className="grid gap-3 sm:grid-cols-3">
          {[
            ['CO₂', `${reading.co2_ppm} ppm`],
            ['Temperature', `${reading.temperature_c.toFixed(1)} °C`],
            ['Humidity', `${reading.humidity_percent.toFixed(1)}%`],
          ].map(([label, value]) => <Card key={label} className="gap-1 p-4">
            <p className="text-sm text-muted-foreground">{label}</p>
            <p className="text-2xl font-semibold tabular-nums">{value}</p>
          </Card>)}
        </div>
        <p className="text-sm text-muted-foreground">Last reading {new Date(reading.timestamp * 1000).toLocaleString()}</p>
      </>}
    </TabsContent>
    <TabsContent value="settings" className="space-y-3">
      {settings.data ? <QingpingSetup device={device} settings={settings.data} onSaved={onUpdated} />
        : <p className="text-sm text-muted-foreground">{settings.error ? String(settings.error) : 'Loading settings…'}</p>}
      <RemoveDeviceButton disabled={isRemoving} onRemove={onRemove} description={`Remove ${device.name} from Frog.`} />
    </TabsContent>
  </Tabs>
}
