import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { useMutation, useQuery } from '@tanstack/react-query'
import { invoke } from '@/lib/frog-api'
import { useState } from 'react'

type RelaySettings =
  | { mode: 'off' }
  | { mode: 'use_relay'; address: string; peer_id: string }
  | { mode: 'host_relay'; address: string }

type RelayStatus = { settings: RelaySettings; peer_id: string; connected: boolean; error?: string }

export default function FrogRelaySettings() {
  const status = useQuery({
    queryKey: ['frog-relay-status'],
    queryFn: () => invoke<RelayStatus>('relay_status'),
    refetchInterval: 3000,
  })

  return <Card className="gap-4 p-5">
    <div>
      <h2 className="text-sm font-semibold">Frog relay</h2>
      <p className="mt-1 text-sm text-muted-foreground">Connect Frog devices across networks.</p>
    </div>
    {status.isPending && <p role="status" className="text-sm text-muted-foreground">Loading relay settings…</p>}
    {status.isError && <p role="alert" className="text-sm text-destructive">{String(status.error)}</p>}
    {status.data && <RelayForm key={JSON.stringify(status.data.settings)} status={status.data}
      refresh={() => void status.refetch()} />}
  </Card>
}

function RelayForm({ status, refresh }: { status: RelayStatus; refresh: () => void }) {
  const [mode, setMode] = useState(status.settings.mode)
  const [address, setAddress] = useState(status.settings.mode !== 'off' ? status.settings.address : '')
  const [peer, setPeer] = useState(status.settings.mode === 'use_relay' ? status.settings.peer_id : '')
  const save = useMutation({
    mutationFn: () => {
      const settings: RelaySettings = mode === 'use_relay' ? { mode, address: address.trim(), peer_id: peer.trim() }
        : mode === 'host_relay' ? { mode, address: address.trim() } : { mode }
      return invoke('save_relay_settings', { settings })
    },
    onSuccess: refresh,
  })

  return <form className="space-y-3" onSubmit={event => { event.preventDefault(); save.mutate() }}>
    <Label className="grid gap-2">Relay mode
      <select className="h-10 rounded-md border bg-background px-3" value={mode}
        onChange={event => setMode(event.target.value as RelaySettings['mode'])}>
        <option value="off">Off</option>
        <option value="use_relay">Use a relay</option>
        <option value="host_relay">Host a relay</option>
      </select>
    </Label>
    {mode !== 'off' && <Label className="grid gap-2">{mode === 'host_relay' ? 'Advertised relay address' : 'Relay address'}
        <Input value={address} onChange={event => setAddress(event.target.value)}
          autoCapitalize="none" spellCheck={false} placeholder="ws://amogos.pro:47921" required />
      </Label>}
    {mode === 'use_relay' &&
      <Label className="grid gap-2">Relay server peer ID
        <Input value={peer} onChange={event => setPeer(event.target.value)} autoCapitalize="none" spellCheck={false} required />
      </Label>}
    <div className="space-y-1 text-sm text-muted-foreground">
      <p>This device’s relay peer ID</p>
      <p className="break-all font-mono text-xs select-all">{status.peer_id}</p>
      {status.settings.mode !== 'off' && <p role="status">{status.connected ? 'Relay ready' : 'Connecting relay…'}</p>}
      {status.error && <p role="alert" className="text-destructive">{status.error}</p>}
    </div>
    {save.isError && <p role="alert" className="text-sm text-destructive">{String(save.error)}</p>}
    <Button type="submit" disabled={save.isPending}>{save.isPending ? 'Saving…' : 'Save relay settings'}</Button>
  </form>
}
