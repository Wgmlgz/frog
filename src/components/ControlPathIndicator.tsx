import { invoke } from '@tauri-apps/api/core'
import { useQuery } from '@tanstack/react-query'
import { Link2Off, Network, Radio } from 'lucide-react'

type ControlTarget =
  | { type: 'device_controls' }
  | { type: 'frog_peer'; device_id: string }
  | { type: 'workflow'; executor: string | null }

type ControlPath = { name: string; route: 'lan' | 'relay' | null }

export default function ControlPathIndicator({ target }: { target: ControlTarget }) {
  const { data: path, isError } = useQuery({
    queryKey: ['device-control-path', target],
    queryFn: () => invoke<ControlPath | null>('device_control_path', { target }),
    refetchInterval: 5000,
    retry: false,
  })
  if (isError || !path) return null

  const Icon = path.route === 'relay' ? Radio : path.route === 'lan' ? Network : Link2Off
  const label = path.route === 'relay' ? 'Relay' : path.route === 'lan' ? 'LAN' : 'Unavailable'
  const description = path.route ? `Via ${path.name} over ${label === 'LAN' ? 'the LAN' : 'the relay'}` : `${path.name} is unavailable`

  return <div role="status" aria-label={description} title={description}
    className="flex max-w-[50%] shrink-0 items-center gap-1.5 rounded-md border bg-card px-2 py-1.5 text-xs text-muted-foreground desktop:max-w-64">
    <Icon size={14} className="shrink-0" aria-hidden="true" />
    <span className="min-w-0 truncate">{path.name}</span>
    <span className="shrink-0 font-medium text-foreground">{label}</span>
  </div>
}
