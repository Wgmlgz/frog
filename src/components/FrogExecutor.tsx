import { Card } from '@/components/ui/card'
import { Label } from '@/components/ui/label'
import { invoke } from '@/lib/frog-api'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'

type ExecutorMode = 'always' | 'relay_only' | 'never'
type Executors = { local: string; executor: string | null; mode: ExecutorMode; peers: { id: string; name: string }[] }
const executorKey = ['frog-executors'] as const

function useExecutors() {
  return useQuery({ queryKey: executorKey, queryFn: () => invoke<Executors>('device_executors') })
}

function ExecutorSelect({ label, selected, onSelect, disabled }: {
  label: string; selected: string | null; onSelect: (value: string | null) => void; disabled?: boolean
}) {
  const executors = useExecutors()
  if (!selected && (executors.data?.peers.length ?? 0) < 2) return null
  const choices = executors.data?.peers.filter(peer => peer.id !== executors.data?.local) ?? []
  const remote = selected !== executors.data?.local ? selected : null

  return <Label className="grid gap-2">
    {label}
    <select className="h-10 rounded-md border bg-background px-3"
      value={remote ?? ''} disabled={disabled || !executors.data}
      onChange={event => onSelect(event.target.value || null)}>
      <option value="">This Frog</option>
      {remote && !choices.some(peer => peer.id === remote) && <option value={remote}>Unavailable Frog</option>}
      {choices.map(peer => <option key={peer.id} value={peer.id}>{peer.name}</option>)}
    </select>
  </Label>
}

export function SetupExecutor({ executor, onChange }: {
  executor: string | null; onChange: (executor: string | null) => void
}) {
  return <div className="mb-3"><ExecutorSelect label="Run on" selected={executor} onSelect={onChange} /></div>
}

export function DefaultDeviceExecutor() {
  const client = useQueryClient()
  const executors = useExecutors()
  const save = useMutation({
    mutationFn: (executor: string) => invoke<void>('set_default_device_executor', { executor }),
    onSuccess: (_, executor) => {
      client.setQueryData<Executors>(executorKey, current => current && { ...current, executor })
      return client.invalidateQueries()
    },
  })
  const saveMode = useMutation({
    mutationFn: (mode: ExecutorMode) => invoke<void>('set_device_executor_mode', { mode }),
    onSuccess: (_, mode) => {
      client.setQueryData<Executors>(executorKey, current => current && { ...current, mode })
      return client.invalidateQueries()
    },
  })

  const selected = executors.data?.executor ?? executors.data?.local ?? ''
  return <Card className="gap-3 p-5">
    <Label className="grid gap-2">
      Run device controls on
      <select className="h-10 rounded-md border bg-background px-3"
        value={selected} disabled={save.isPending || !executors.data}
        onChange={event => save.mutate(event.target.value)}>
        {!executors.data && <option value="">Loading Frog devices…</option>}
        {selected && !executors.data?.peers.some(peer => peer.id === selected) &&
          <option value={selected}>Unavailable Frog</option>}
        {executors.data?.peers.map(peer => <option key={peer.id} value={peer.id}>{peer.name}</option>)}
      </select>
    </Label>
    <Label className="grid gap-2">
      When to use the selected controller
      <select className="h-10 rounded-md border bg-background px-3"
        value={executors.data?.mode ?? 'always'} disabled={saveMode.isPending || !executors.data}
        onChange={event => saveMode.mutate(event.target.value as ExecutorMode)}>
        <option value="always">Always</option>
        <option value="relay_only">Relay only</option>
        <option value="never">Never</option>
      </select>
    </Label>
    {executors.isError && <p role="alert" className="text-sm text-destructive">{String(executors.error)}</p>}
    {save.isError && <p role="alert" className="text-sm text-destructive">{String(save.error)}</p>}
    {saveMode.isError && <p role="alert" className="text-sm text-destructive">{String(saveMode.error)}</p>}
  </Card>
}
