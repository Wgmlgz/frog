import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { useMutation, useQuery } from '@tanstack/react-query'
import { ChevronRight } from 'lucide-react'
import { toast } from 'sonner'
import GateIcon from './GateIcon'
import type { Device } from '../types'
import { GateSnapshot } from './GateFeed'
import GateOpenButton from './GateOpenButton'
import { intelpark, message, useGate } from './intelpark'

const headerButton = 'h-12 w-full min-w-0 flex-col gap-1 px-0.5 text-[11px] leading-none has-[>svg]:px-0.5'

export default function GateQuickControls({ gates, loading, selectedId, onSelect, onDetails, onAdd }: {
  gates: Device[]; loading: boolean; selectedId: string | null; onSelect: (deviceId: string) => void
  onDetails: (deviceId: string) => void; onAdd: () => void
}) {
  const gateButtons = gates.map(item => ({
    item,
    label: item.name.match(/(?:№|#)\s*(\d+)/)?.[1] ?? item.name.trim().match(/\d+$/)?.[0] ?? item.name,
  })).sort((a, b) => a.label.localeCompare(b.label, undefined, { numeric: true }))
  const selected = gates.find(gate => gate.id === selectedId) ?? gateButtons[0]?.item
  const gate = useGate(selected?.id)
  const targets = useQuery({
    queryKey: ['intelpark', 'openable-gates', gates.map(gate => gate.id).sort()],
    queryFn: () => intelpark('openable_gates'),
    networkMode: 'always',
    enabled: gates.length > 0,
  })
  const openAll = useMutation({
    mutationFn: (deviceIds: string[]) => intelpark('open_gates', { deviceIds }),
    networkMode: 'always',
    onSuccess: ({ accepted, total }) => {
      if (accepted === total) toast.success(`Intelpark accepted all ${total} opening commands`)
      else toast.error(`Intelpark accepted ${accepted} of ${total} opening commands`)
    },
    onError: error => { toast.error(message(error)); void targets.refetch() },
  })
  const openableIds = targets.data ?? []

  return <Card asChild className="min-w-0 gap-0 p-3"><section aria-label="Gates">
    <div className="mb-3 grid grid-cols-[auto_minmax(0,1fr)] items-center gap-2">
      <div>
        <h2 className="mb-1 text-base font-semibold">Gates</h2>
        <p className="text-xs text-muted-foreground">
          {loading ? 'Loading gates…' : `${gates.length} ${gates.length === 1 ? 'gate' : 'gates'}`}
        </p>
      </div>
      {selected && <div className="grid min-w-0 grid-cols-3 gap-1">
        <GateOpenButton key={selected.id} gate={selected} disabled={!gate.data} compact className={headerButton} />
        <Button size="sm" variant="outline" className={headerButton} onClick={() => onDetails(selected.id)}>
          <ChevronRight aria-hidden="true" />
          <span className="max-w-full truncate">Details</span>
        </Button>
        <Button size="sm" variant="outline" className={headerButton} aria-label="Open all gates"
          disabled={!openableIds.length || openAll.isPending} onClick={() => openAll.mutate(openableIds)}>
          <GateIcon aria-hidden="true" />
          <span className="max-w-full truncate">{openAll.isPending ? 'Sending…' : 'Open all'}</span>
        </Button>
      </div>}
    </div>
    {selected ? <div className="flex flex-1 flex-col gap-3">
      <div className="grid grid-cols-[minmax(0,1fr)_2.25rem] gap-2">
        <div className="relative aspect-video min-w-0 overflow-hidden rounded-lg bg-muted">
          {gate.data?.snapshot ? <>
            <GateSnapshot key={selected.id} ticket={gate.data.snapshot} name={selected.name} cover />
            <span className="pointer-events-none absolute left-2 top-2 max-w-[calc(100%-1rem)] truncate rounded bg-black/70 px-2 py-1 text-xs text-white" title={selected.name}>{selected.name}</span>
          </> : <p role={gate.error ? 'alert' : 'status'} className="absolute inset-0 grid place-content-center gap-1 px-3 text-center text-xs text-muted-foreground">
            <span className="font-medium text-foreground">{selected.name}</span>
            {gate.error ? message(gate.error) : gate.isPending ? 'Loading snapshot…' : 'See gate details for available feeds.'}
          </p>}
        </div>
        <div className="relative">
          <div role="group" aria-label="Select gate" className="absolute inset-0 flex flex-col items-center gap-0.5 overflow-y-auto">
            {gateButtons.map(({ item, label }) => <Button key={item.id} size="icon-sm"
              variant={item.id === selected.id ? 'default' : 'outline'} className="h-auto max-h-8 min-h-5 w-8 flex-1"
              aria-pressed={item.id === selected.id} aria-label={item.name} title={item.name}
              onClick={() => onSelect(item.id)}><span className="max-w-full truncate">{label}</span></Button>)}
          </div>
        </div>
      </div>
    </div> : <div className="my-auto flex flex-col items-center gap-3 py-5 text-muted-foreground">
      <GateIcon className="size-7" aria-hidden="true" />
      {loading ? <p className="text-sm" role="status">Finding saved gates…</p> :
        <Button variant="outline" onClick={onAdd}>Add a gate</Button>}
    </div>}
  </section></Card>
}
