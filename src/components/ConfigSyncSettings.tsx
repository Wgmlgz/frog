import { invoke } from '@tauri-apps/api/core'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { toast } from 'sonner'

type Status = {
  enabled: boolean
  revision: number | null
  local_revision: number
  peer_count: number
  connected: boolean
  conflicts: { key: string; label: string; choices: string[] }[]
}

const statusKey = ['config-sync-status'] as const

function choiceLabel(choice: string): string {
  const value: unknown = JSON.parse(choice)
  return typeof value === 'string' ? value : JSON.stringify(value)
}

export default function ConfigSyncSettings() {
  const queryClient = useQueryClient()
  const status = useQuery({
    queryKey: statusKey,
    queryFn: () => invoke<Status>('config_sync_status'),
    refetchInterval: 5000,
  })
  const refresh = () => void queryClient.invalidateQueries({ queryKey: statusKey })
  const configure = useMutation({
    mutationFn: (enabled: boolean) => invoke('configure_config_sync', { enabled }),
    onSuccess: refresh,
    onError: error => toast.error(String(error)),
  })
  const resolve = useMutation({
    mutationFn: ({ key, value }: { key: string; value: string }) => invoke('resolve_config_sync', { key, value }),
    onSuccess: refresh,
    onError: error => toast.error(String(error)),
  })
  return <Card className="gap-4 p-5">
    <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
      <h2 className="text-sm font-semibold">Config sync</h2>
      {status.data?.revision != null && <span className="text-sm tabular-nums text-muted-foreground"
        title="Matching synced settings have the same revision">Revision {status.data.revision}</span>}
    </div>
    {status.error && <p role="alert" className="text-sm text-destructive">{String(status.error)}</p>}
    {status.data && <>
      <p className="text-sm text-muted-foreground">
        {status.data.enabled
          ? status.data.connected ? 'Connected to a sync peer.' : 'Sync is on · waiting for a peer.'
          : 'Sync is off. Turning it on shares device settings with saved Frogs that also have sync on.'}
      </p>
      <p className="text-sm tabular-nums text-muted-foreground">Local revision {status.data.local_revision}</p>
      {status.data.peer_count === 0 &&
        <p className="text-sm text-muted-foreground">Add another Frog in Devices to sync with it.</p>}
      <div>
        <Button variant={status.data.enabled ? 'outline' : 'default'} disabled={configure.isPending}
          onClick={() => configure.mutate(!status.data.enabled)}>
          {status.data.enabled ? 'Turn off sync' : 'Turn on sync'}
        </Button>
      </div>
      {status.data.conflicts.map(({ key, label, choices }) => <div key={key} className="space-y-2 rounded-lg border p-3">
        <p className="text-sm font-medium">Resolve {label}</p>
        <div className="flex flex-wrap gap-2">
          {choices.map(value => <Button key={value} variant="outline" className="h-auto max-w-full whitespace-normal break-all"
            disabled={resolve.isPending} onClick={() => resolve.mutate({ key, value })}>{choiceLabel(value)}</Button>)}
        </div>
      </div>)}
    </>}
  </Card>
}
