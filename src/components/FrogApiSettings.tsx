import ConfirmAction from '@/components/ConfirmAction'
import FrogRelaySettings from '@/components/FrogRelaySettings'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { useMutation, useQuery } from '@tanstack/react-query'
import { invoke } from '@/lib/frog-api'
import { Copy, RotateCw } from 'lucide-react'
import { toast } from 'sonner'

type ApiStatus = {
  running: boolean
  port: number
  addresses: string[]
  peer_id: string | null
  error: string | null
}

const statusKey = ['frog-api-status'] as const

export default function FrogApiSettings() {
  const status = useQuery({
    queryKey: statusKey,
    queryFn: () => invoke<ApiStatus>('api_status'),
    refetchInterval: 5000,
  })
  const copy = useMutation({
    mutationFn: () => invoke('copy_api_token'),
    onSuccess: () => toast.success('API token copied.'),
    onError: error => toast.error(String(error)),
  })
  const rotate = useMutation({
    mutationFn: () => invoke('rotate_api_token'),
    onSuccess: () => toast.success('API token replaced. Copy the new token to your other Frog instances.'),
    onError: error => toast.error(String(error)),
  })

  const busy = copy.isPending || rotate.isPending

  return <div className="space-y-3"><Card className="gap-4 p-5">
    <div>
      <h2 className="text-sm font-semibold">Frog API</h2>
      <p className="mt-1 text-sm text-muted-foreground">This device’s token grants full API access while Frog is running. Use it on a trusted local network.</p>
    </div>
    {status.isError && <p role="alert" className="text-sm text-destructive">{String(status.error)}</p>}
    {status.isPending && <p role="status" className="text-sm text-muted-foreground">Checking the Frog API…</p>}
    {status.data && <>
      {!status.data.running ? <p role="status" className="text-sm text-muted-foreground">{status.data.error ?? 'The Frog API is starting…'}</p>
        : status.data.addresses.length ? <ul className="space-y-1">
          {status.data.addresses.map(address => <li className="break-all font-mono text-xs" key={address}>http://{address}:{status.data.port}</li>)}
        </ul> : <p className="text-sm text-muted-foreground">Listening on port {status.data.port}. No LAN IPv4 address found.</p>}
      <div className="flex flex-wrap gap-2 border-t pt-4">
        <Button variant="outline" disabled={busy} onClick={() => copy.mutate()}><Copy /> Copy API token</Button>
        <ConfirmAction title="Replace the API token?" description="Update the saved token for this device on your other Frog instances."
          label="Replace token" destructive onConfirm={() => rotate.mutate()}>
          <Button variant="outline" disabled={busy}><RotateCw /> Replace token</Button>
        </ConfirmAction>
      </div>
    </>}
  </Card><FrogRelaySettings /></div>
}
