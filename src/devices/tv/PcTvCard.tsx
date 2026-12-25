import ConfirmAction from '@/components/ConfirmAction'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { invoke } from '@/lib/frog-api'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { LoaderCircle, Monitor, Power, Tv2 } from 'lucide-react'
import { toast } from 'sonner'
import type { Device } from '../types'
import type { AudioState, TvConfig } from './TvPanel'
import TvAudioButtons from './TvAudioButtons'

type Target = 'pc' | 'tv' | 'both'
type Command = { target: Target; on: boolean }
const poll = { retry: false, refetchInterval: 10000 }

export default function PcTvCard({ pc, tv, onOpen }: { pc: Device; tv: Device; onOpen: (id: string) => void }) {
  const client = useQueryClient()
  const pcState = useQuery({
    ...poll, queryKey: ['frog-peer-state', pc.id],
    queryFn: () => invoke<{ actions: string[] }>('frog_peer_state', { deviceId: pc.id }),
  })
  const tvState = useQuery({
    ...poll, queryKey: ['tv-status', tv.id, tv.address],
    queryFn: () => invoke<string>('tv_status', { deviceId: tv.id }),
  })
  const pcOn = pcState.isSuccess
  const tvOn = tvState.isSuccess && ['active', 'connected'].includes(tvState.data)
  const config = useQuery({
    queryKey: ['tv-config', tv.id], queryFn: () => invoke<TvConfig>('get_config', { deviceId: tv.id }),
  })
  const audio = useQuery({
    ...poll, queryKey: ['tv-state', tv.id], enabled: tvOn && !!config.data?.has_root_private_key,
    queryFn: () => invoke<AudioState>('get_state', { deviceId: tv.id }),
  })
  const control = useMutation({
    mutationFn: ({ command, args }: { command: string; args?: Record<string, unknown> }) =>
      invoke<AudioState | null>(command, { deviceId: tv.id, ...args }),
    onSuccess: data => {
      if (data) client.setQueryData(['tv-state', tv.id], data)
      void client.invalidateQueries({ queryKey: ['tv-devices', tv.id] })
    },
    onError: error => toast.error(String(error)),
  })
  const power = useMutation({
    mutationFn: async ({ target, on }: Command) => {
      const jobs: { name: string; request: Promise<string | null> }[] = []
      if (target !== 'tv' && pcOn !== on) jobs.push({
        name: pc.name, request: invoke('frog_peer_power', { deviceId: pc.id, action: on ? 'wake' : 'shutdown' }),
      })
      if (target !== 'pc' && tvOn !== on) jobs.push({
        name: tv.name, request: invoke('remote_button', { deviceId: tv.id, button: on ? 'POWER_ON' : 'POWER_OFF' }),
      })
      const results = await Promise.allSettled(jobs.map(job => job.request))
      results.forEach((result, i) => {
        const name = jobs[i].name
        if (result.status === 'rejected') toast.error(`${name} · ${result.reason}`)
        else if (result.value === 'unconfirmed') toast.warning(`${name} · Shutdown unconfirmed`)
        else toast.success(`${name} · ${on ? 'Wake packet sent' : 'Power off requested'}`)
      })
      await new Promise(resolve => setTimeout(resolve, 3000))
      await Promise.all([pcState.refetch(), tvState.refetch()])
    },
  })
  const busy = power.isPending || control.isPending
  function toggle(target: Target, active: boolean, name: string) {
    const shutdown = active && target !== 'tv'
    const pending = power.isPending && power.variables.target === target
    const disabled = busy || (target !== 'pc' && !tvState.isSuccess) || (target !== 'tv' && pcState.isPending)
      || (shutdown && !pcState.data?.actions.includes('shutdown'))
    const label = `Turn ${name} ${active ? 'off' : 'on'}`
    const command = () => power.mutate({ target, on: !active })
    const button = <Button variant={active ? 'default' : 'outline'} size={target === 'both' ? 'icon-lg' : 'icon'}
      aria-label={label} title={label} aria-pressed={active} disabled={disabled} onClick={shutdown ? undefined : command}>
      {pending ? <LoaderCircle className="animate-spin" /> : <Power />}
    </Button>
    return shutdown ? <ConfirmAction title={`${label}?`} label="Shut down" destructive onConfirm={command}
      description={`Save your work on ${pc.name} before shutting down.${target === 'both' ? ' The TV will also turn off.' : ''}`}>
      {button}
    </ConfirmAction> : button
  }

  return <Card asChild className="@container gap-3 p-4 desktop:gap-4 desktop:p-5">
    <section aria-label="PC and TV">
      <div className="flex items-center justify-between">
        <div>
          <h2 className="mb-1 text-base font-semibold desktop:text-lg">PC &amp; TV</h2>
          <p className="text-xs text-muted-foreground">{pcState.isPending || tvState.isPending ? 'Checking devices…'
            : power.isPending ? 'Updating power…' : `2 devices · ${Number(pcOn) + Number(tvOn)} on`}</p>
        </div>
        {toggle('both', pcOn && tvOn, 'PC and TV')}
      </div>
      <div className="grid gap-2 @[17.5rem]:grid-cols-2">
        {([['pc', pc, Monitor, pcOn, pcState], ['tv', tv, Tv2, tvOn, tvState]] as const).map(([id, device, Icon, active, state]) =>
          <div key={id} className="flex min-w-0 items-center gap-1 rounded-lg border border-border p-2">
            <button className="flex min-w-0 flex-1 items-center @[17.5rem]:flex-col @[17.5rem]:items-start @[22rem]:flex-row @[22rem]:items-center gap-x-2 gap-y-1 text-left" onClick={() => onOpen(device.id)}>
              <Icon className={`size-5 ${active ? 'text-foreground' : 'text-muted-foreground'}`} />
              <span className="min-w-0 max-w-full">
                <span className="block truncate text-xs font-medium @[22rem]:text-sm">{device.name}</span>
                <span className="flex items-center gap-1.5 text-xs text-muted-foreground">
                  <span className={`size-1.5 rounded-full ${active ? 'bg-emerald-500' : 'bg-muted-foreground/50'}`} />
                  {state.isPending ? 'Checking' : state.isError ? 'Offline' : active ? 'On' : 'Standby'}
                </span>
              </span>
            </button>
            {toggle(id, active, device.name)}
          </div>)}
      </div>
      <div className="mt-auto">
        <TvAudioButtons deviceId={tv.id} enabled={tvOn} busy={busy} output={audio.data?.sound_output}
          address={config.data?.has_root_private_key ? config.data.preferred_bluetooth_address : undefined}
          run={(command, args) => control.mutate({ command, args })}
          pressOk={() => control.mutate({ command: 'remote_button', args: { button: 'ENTER' } })} />
      </div>
    </section>
  </Card>
}
