import ConfirmAction from '@/components/ConfirmAction'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { invoke } from '@tauri-apps/api/core'
import { Moon, Power, RotateCw, Settings, Trash2, Zap } from 'lucide-react'
import { useState } from 'react'
import ComputerSettings, { type ComputerOptions } from './ComputerSettings'
import type { Device } from '../types'

const actions = [
  { id: 'sleep', label: 'Sleep', icon: Moon, description: 'The computer will suspend and active connections may drop.' },
  { id: 'restart', label: 'Restart', icon: RotateCw, description: 'The computer will reboot. Save any open work first.' },
  { id: 'shutdown', label: 'Shut down', icon: Power, description: 'The computer will turn off. Save any open work first.' },
] as const

type PowerAction = typeof actions[number]['id'] | 'wake'
type PowerResult = 'wake_sent' | 'accepted' | 'unconfirmed'

export default function ComputerPanel({ device, onUpdated, onRemove, isRemoving }: {
  device: Device
  onUpdated: () => void
  onRemove: () => void
  isRemoving: boolean
}) {
  const [editing, setEditing] = useState(false)
  const [feedback, setFeedback] = useState<{ text: string; error?: boolean }>()
  const queryClient = useQueryClient()
  const queryKey = ['computer', device.id] as const
  const settings = useQuery({
    queryKey,
    queryFn: () => invoke<ComputerOptions>('get_computer', { deviceId: device.id }),
  })
  const check = useMutation({
    mutationFn: () => invoke('check_computer', { deviceId: device.id }),
    onMutate: () => setFeedback(undefined),
    onSuccess: () => setFeedback({ text: 'Connection and operating system verified.' }),
    onError: error => setFeedback({ text: String(error), error: true }),
  })
  const power = useMutation({
    mutationFn: (action: PowerAction) => invoke<PowerResult>('computer_power', { deviceId: device.id, action }),
    onMutate: () => setFeedback(undefined),
    onSuccess: result => setFeedback({
      text: result === 'wake_sent' ? 'Wake packet sent. Give the computer time to start, then check the connection.'
        : result === 'accepted' ? 'Power command accepted.'
          : 'Command sent. The computer did not report a result. Check its state before trying again.',
    }),
    onError: error => setFeedback({ text: String(error), error: true }),
  })
  const busy = check.isPending || power.isPending || isRemoving

  if (editing && settings.data) return <ComputerSettings device={device} settings={settings.data}
    onCancel={() => setEditing(false)} onSaved={() => {
      void queryClient.invalidateQueries({ queryKey })
      onUpdated()
      setFeedback(undefined)
      setEditing(false)
    }} />

  return <div className="space-y-3">
    <Card className="gap-4 p-5">
      <h2 className="font-semibold">Power controls</h2>
      {settings.isPending && <p role="status" className="text-sm text-muted-foreground">Loading computer settings…</p>}
      {settings.isError && <p role="alert" className="text-sm text-destructive">{String(settings.error)}</p>}
      {settings.data && <>
        <div className="grid grid-cols-2 gap-2">
          <Button size="lg" disabled={busy || !settings.data.mac} onClick={() => power.mutate('wake')}>
            <Zap />{power.isPending && power.variables === 'wake' ? 'Sending…' : 'Wake'}
          </Button>
          {actions.map(({ id, label, icon: Icon, description }) =>
            <ConfirmAction key={id} title={`${label} ${device.name}?`} label={label}
              description={description} destructive={id === 'shutdown'} onConfirm={() => power.mutate(id)}>
              <Button variant="outline" size="lg" disabled={busy}>
                <Icon />{power.isPending && power.variables === id ? 'Sending…' : label}
              </Button>
            </ConfirmAction>
          )}
        </div>
        {!settings.data.mac && <p className="text-sm text-muted-foreground">Add an Ethernet MAC in settings to enable Wake.</p>}
        <Button variant="outline" className="w-fit" disabled={busy} onClick={() => check.mutate()}>
          {check.isPending ? 'Checking…' : 'Check connection'}
        </Button>
      </>}
      {feedback && <p role={feedback.error ? 'alert' : 'status'}
        className={`break-words text-sm ${feedback.error ? 'text-destructive' : 'text-muted-foreground'}`}>{feedback.text}</p>}
    </Card>
    <div className="flex flex-wrap gap-2">
      <Button variant="outline" disabled={busy || !settings.data || settings.isFetching} onClick={() => setEditing(true)}>
        <Settings /> Settings
      </Button>
      <ConfirmAction title={`Remove ${device.name}?`} description="This removes the computer and its saved connection credentials from Frog."
        label="Remove computer" destructive onConfirm={onRemove}>
        <Button variant="outline" disabled={busy}><Trash2 /> Remove</Button>
      </ConfirmAction>
    </div>
  </div>
}
