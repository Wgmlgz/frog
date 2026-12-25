import { Button } from '@/components/ui/button'
import { invoke } from '@/lib/frog-api'
import { useQuery } from '@tanstack/react-query'
import { Headphones, Volume2 } from 'lucide-react'

type PairedDevice = { name: string; address: string; state: boolean }

export default function TvAudioButtons({ deviceId, address, output, enabled, busy, run, pressOk, showStatus }: {
  deviceId: string
  address?: string
  output?: string
  enabled: boolean
  busy: boolean
  run: (command: string, args?: Record<string, unknown>) => void
  pressOk: () => void
  showStatus?: boolean
}) {
  const devices = useQuery({
    queryKey: ['tv-devices', deviceId],
    queryFn: () => invoke<PairedDevice[]>('get_paired_devices', { deviceId }),
    enabled: enabled && !!address, refetchInterval: 15000, retry: false,
  })
  const headphones = devices.data?.find(device => device.address.toLowerCase() === address?.toLowerCase())
  const style = 'h-16 min-w-0 flex-col gap-1 rounded-lg text-xs has-[>svg]:px-1 aria-pressed:ring-1 aria-pressed:ring-foreground/40'
  return <>
    <div className="grid grid-cols-[1fr_1fr_3rem] gap-2">
      <Button variant="outline" className={style} aria-pressed={enabled && output === 'tv_speaker'}
        disabled={!enabled || busy || !address} onClick={() => run('set_output', { output: 'tv_speaker' })}>
        <Volume2 className="size-5" /><span className="whitespace-normal">TV speakers</span>
      </Button>
      <Button variant="outline" className={style} aria-pressed={enabled && output === 'bt_soundbar'}
        disabled={!enabled || busy || !address} onClick={() => run('connect_headphones')}>
        <Headphones className="size-5" /><span className="max-w-full whitespace-normal break-words leading-tight">{headphones?.name ?? 'Headphones'}</span>
      </Button>
      <Button variant="outline" className="h-16 rounded-lg px-1" disabled={!enabled} onClick={pressOk}>OK</Button>
    </div>
    {showStatus && <div className="mt-2 flex items-center gap-2 text-xs text-muted-foreground">
      <span className={`size-1.5 rounded-full ${headphones?.state ? 'bg-foreground' : 'bg-muted-foreground'}`} />
      {headphones ? headphones.state ? 'Headphones connected' : 'Headphones paired, ready to connect'
        : devices.isFetching ? 'Checking paired headphones…' : 'Headphones unavailable'}
    </div>}
  </>
}
