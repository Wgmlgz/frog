import ConfirmAction from '@/components/ConfirmAction'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { invoke } from '@tauri-apps/api/core'
import { Copy } from 'lucide-react'
import { toast } from 'sonner'

type ApiStatus = {
  supported: boolean
  running: boolean
  enabled: boolean
  port: number
  addresses: string[]
  error: string | null
}

const statusKey = ['computer-api-status'] as const

export default function ComputerApiSettings() {
  const client = useQueryClient()
  const status = useQuery({
    queryKey: statusKey,
    queryFn: () => invoke<ApiStatus>('computer_api_status'),
    refetchInterval: query => query.state.data?.enabled && !query.state.data.running ? 1500 : false,
  })
  const toggle = useMutation({
    mutationFn: (enabled: boolean) => invoke<ApiStatus>('set_computer_api', { enabled }),
    onSuccess: updated => client.setQueryData(statusKey, updated),
    onError: error => toast.error(String(error)),
  })
  const copy = useMutation({
    mutationFn: () => invoke('copy_computer_api_token'),
    onSuccess: () => toast.success('API token copied. Clear your clipboard after pairing.'),
    onError: error => toast.error(String(error)),
  })

  if (!status.data?.supported) return null

  return <Card className="gap-3 p-5">
    <div>
      <h2 className="text-sm font-semibold">LAN power API</h2>
      <p className="mt-1 text-sm text-muted-foreground">
        Allow other devices on your local network to sleep, restart, or shut down this computer.
        The API uses a bearer token over HTTP. Enable it on a trusted network.
      </p>
    </div>
    {status.data.error && <p role="alert" className="text-sm text-destructive">{status.data.error}</p>}
    {status.data.enabled ? <>
      {!status.data.running ? <p role="status" className="text-sm text-muted-foreground">The LAN power API is enabled. Its receiver is offline.</p> : status.data.addresses.length ? <ul className="space-y-1">
        {status.data.addresses.map(address => <li className="break-all font-mono text-xs" key={address}>http://{address}:{status.data.port}</li>)}
      </ul> : <p className="text-sm text-muted-foreground">Listening on port {status.data.port}. No LAN IPv4 address found.</p>}
      <div className="flex flex-wrap gap-2">
        <Button variant="outline" disabled={copy.isPending || toggle.isPending} onClick={() => copy.mutate()}>
          <Copy /> Copy API token
        </Button>
        <ConfirmAction title="Disable the LAN power API?" description="Controllers using this token will need a new token when the API is enabled again."
          label="Disable API" destructive onConfirm={() => toggle.mutate(false)}>
          <Button variant="outline" disabled={toggle.isPending}>Disable API</Button>
        </ConfirmAction>
      </div>
    </> : <Button className="w-fit" disabled={toggle.isPending} onClick={() => toggle.mutate(true)}>Enable API</Button>}
  </Card>
}
