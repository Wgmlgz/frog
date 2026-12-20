import { invoke } from '@tauri-apps/api/core'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { toast } from 'sonner'

type Status = {
  enabled: boolean
  revision: number | null
  connected: boolean
}

const statusKey = ['config-sync-status'] as const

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
  return <Card className="gap-4 p-5">
    <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
      <h2 className="text-sm font-semibold">Config sync</h2>
      {status.data?.revision != null && <span className="text-sm tabular-nums text-muted-foreground"
        title="Revision of the full configuration">Revision {status.data.revision}</span>}
    </div>
    {status.error && <p role="alert" className="text-sm text-destructive">{String(status.error)}</p>}
    {status.data && <>
      <p className="text-sm text-muted-foreground">
        {status.data.enabled
          ? status.data.connected ? 'Connected to a sync peer.' : 'Sync is on · waiting for an encrypted peer.'
          : 'Sync is off. Turning it on shares the full configuration, including credentials and account sessions, with saved Frogs that also enable full sync.'}
      </p>
      <div>
        <Button variant={status.data.enabled ? 'outline' : 'default'} disabled={configure.isPending}
          onClick={() => configure.mutate(!status.data.enabled)}>
          {status.data.enabled ? 'Turn off sync' : 'Turn on sync'}
        </Button>
      </div>
    </>}
  </Card>
}
