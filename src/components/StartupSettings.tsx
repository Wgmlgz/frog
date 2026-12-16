import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { invoke } from '@tauri-apps/api/core'

type StartupStatus = {
  open_at_login: boolean | null
  receiver_at_boot: boolean | null
}

const settingsKey = ['startup-settings'] as const

export default function StartupSettings() {
  const client = useQueryClient()
  const status = useQuery({
    queryKey: settingsKey,
    queryFn: () => invoke<StartupStatus>('startup_settings'),
  })
  const toggle = useMutation({
    mutationFn: ({ command, enabled }: {
      command: 'set_open_at_login' | 'set_receiver_at_boot'
      enabled: boolean
    }) => invoke(command, { enabled }),
    onSuccess: async () => {
      await Promise.all([
        client.invalidateQueries({ queryKey: settingsKey }),
        client.invalidateQueries({ queryKey: ['frog-api-status'] }),
      ])
    },
  })

  if (status.isError) return <p role="alert" className="text-sm text-destructive">{String(status.error)}</p>
  if (!status.data || status.data.open_at_login === null) return null
  const { open_at_login: login, receiver_at_boot: boot } = status.data

  return <Card className="gap-4 p-5">
    <h2 className="text-sm font-semibold">Startup</h2>
    <div className="flex flex-wrap items-center justify-between gap-2">
      <span className="text-sm">Open Frog at sign-in</span>
      <Button variant="outline" aria-pressed={login} aria-label="Open Frog at sign-in" disabled={toggle.isPending}
        onClick={() => toggle.mutate({ command: 'set_open_at_login', enabled: !login })}>
        {login ? 'On' : 'Off'}
      </Button>
    </div>
    {boot !== null && <div className="flex flex-wrap items-center justify-between gap-2 border-t pt-4">
      <div>
        <p className="text-sm">Start the Frog API before sign-in</p>
        <p className="mt-1 text-xs text-muted-foreground">Keeps this computer reachable from paired clients at the Windows sign-in screen.</p>
      </div>
      <Button variant="outline" aria-pressed={boot} aria-label="Start the Frog API before sign-in" disabled={toggle.isPending}
        onClick={() => toggle.mutate({ command: 'set_receiver_at_boot', enabled: !boot })}>
        {boot ? 'On' : 'Off'}
      </Button>
    </div>}
    {toggle.isError && <p role="alert" className="text-sm text-destructive">{String(toggle.error)}</p>}
  </Card>
}
