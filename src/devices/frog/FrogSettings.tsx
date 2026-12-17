import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { useMutation } from '@tanstack/react-query'
import { invoke } from '@/lib/frog-api'
import { useState } from 'react'
import { toast } from 'sonner'
import type { Device } from '../types'

export type FrogConnection = {
  host: string
  port: number
  has_token: boolean
  relay_peer_id?: string | null
  mac: string
  broadcast: string
}

const defaults: FrogConnection = {
  host: '', port: 47921, has_token: false, mac: '', broadcast: '255.255.255.255',
}

export default function FrogSettings({ device, settings = defaults, disabled, onSaved, onCancel }: {
  device?: Device
  settings?: FrogConnection
  disabled?: boolean
  onSaved: (updated: Device) => void
  onCancel: () => void
}) {
  const [name, setName] = useState(device?.name ?? '')
  const [connection, setConnection] = useState(settings)
  const [token, setToken] = useState('')
  const change = <K extends keyof FrogConnection>(key: K, value: FrogConnection[K]) => {
    setConnection(current => ({ ...current, [key]: value }))
  }
  const save = useMutation({
    mutationKey: ['save-frog', device?.id],
    mutationFn: () => invoke<Device>('save_frog', {
      deviceId: device?.id ?? null,
      name,
      settings: {
        host: connection.host, port: connection.port, token,
        relay_peer_id: connection.relay_peer_id || null,
        mac: connection.mac, broadcast: connection.mac.trim() ? connection.broadcast.trim() : defaults.broadcast,
      },
    }),
    onSuccess: updated => {
      toast.success(device ? 'Frog settings saved' : 'Frog added')
      onSaved(updated)
    },
  })

  return <Card className="p-5">
    <form className="space-y-4" onSubmit={event => {
      event.preventDefault()
      if (!disabled && !save.isPending) save.mutate()
    }}>
      <h2 className="font-semibold">{device ? 'Connection settings' : 'Add Frog'}</h2>
      <Label className="grid gap-2">Name
        <Input required maxLength={80} value={name} onChange={event => setName(event.target.value)} />
      </Label>
      <div className="grid gap-3 sm:grid-cols-2">
        <Label className="grid gap-2">Hostname or IP address
          <Input required autoCapitalize="none" spellCheck={false} value={connection.host} placeholder="192.168.1.50"
            onChange={event => change('host', event.target.value)} />
        </Label>
        <Label className="grid gap-2">API port
          <Input type="number" required min={1} max={65535} value={connection.port || ''}
            onChange={event => change('port', Number(event.target.value))} />
        </Label>
      </div>
      <Label className="grid gap-2">API token
        <Input type="password" required={!settings.has_token} autoComplete="off" spellCheck={false} value={token}
          placeholder={settings.has_token ? 'Leave blank to keep the saved token' : undefined}
          onChange={event => setToken(event.target.value)} />
      </Label>
      <p className="text-sm text-muted-foreground">Copy the token from Settings → Frog API on the receiving device.</p>
      <Label className="grid gap-2">Relay peer ID (optional)
        <Input value={connection.relay_peer_id ?? ''} onChange={event => change('relay_peer_id', event.target.value)}
          autoCapitalize="none" spellCheck={false} placeholder="Learned when Frog connects on the LAN" />
      </Label>
      <div className="grid gap-3 border-t pt-4 sm:grid-cols-2">
        <Label className="grid gap-2">Wake-on-LAN MAC (optional)
          <Input value={connection.mac} placeholder="00:11:22:33:44:55" autoCapitalize="none" spellCheck={false}
            onChange={event => change('mac', event.target.value)} />
        </Label>
        <Label className="grid gap-2">IPv4 broadcast address
          <Input required={!!connection.mac.trim()} disabled={!connection.mac.trim()} value={connection.broadcast}
            spellCheck={false} onChange={event => change('broadcast', event.target.value)} />
        </Label>
      </div>
      {save.isError && <p role="alert" className="break-words text-sm text-destructive">{String(save.error)}</p>}
      <div className="flex flex-wrap gap-2">
        <Button type="submit" disabled={disabled || save.isPending}>{save.isPending ? 'Saving…' : device ? 'Save settings' : 'Add Frog'}</Button>
        <Button type="button" variant="outline" disabled={save.isPending} onClick={onCancel}>Cancel</Button>
      </div>
    </form>
  </Card>
}
