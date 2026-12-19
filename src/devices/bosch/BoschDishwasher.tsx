import { useMutation, useQuery } from '@tanstack/react-query'
import {
  AlertCircle, CheckCircle2, Clock, DoorClosed, DoorOpen, Leaf, List, Pause, Play,
  Power, Radio, RefreshCw, Settings2, Square, Trash2, WashingMachine,
} from 'lucide-react'
import { useState } from 'react'
import ConfirmAction from '@/components/ConfirmAction'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { NativeSelect, NativeSelectOption } from '@/components/ui/native-select'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { invoke } from '@/lib/frog-api'
import type { Device } from '../types'

type Scalar = string | number | boolean | null
type Status = {
  fields: Record<string, Scalar>
  programs: { uid: number; name: string }[]
  canStop: boolean
}
type Action = { type: 'start'; program: number } | { type: 'stop' }

const displayName = (value: string) => value.replace(/([a-z])([A-Z])/g, '$1 $2').replaceAll('_', ' ')
const errorText = (error: unknown) => error instanceof Error ? error.message : String(error)

type Program = Status['programs'][number]

const programNames: Record<string, string> = {
  Auto2: 'Auto', Eco50: 'Eco 50°', Intensiv70: 'Intensive 70°', Quick65: 'Quick 65°',
  NightWash: 'Night wash', MachineCare: 'Machine care',
}
const programName = (name: string) => programNames[name] ?? displayName(name)

function quickPrograms(programs: Program[], saved?: Device['quick_programs']) {
  const preferred = [
    ...((saved ?? []).map(uid => programs.find(program => program.uid === uid))),
    programs.find(program => program.name === 'Eco50'),
    programs.find(program => program.name === 'Auto2'),
    ...programs,
  ]
  const unique = new Map<number, Program>()
  for (const program of preferred) {
    if (program) unique.set(program.uid, program)
    if (unique.size === 2) break
  }
  return [...unique.values()]
}

function duration(seconds: number) {
  const minutes = Math.ceil(seconds / 60)
  const hours = Math.floor(minutes / 60)
  return hours ? `${hours}h ${minutes % 60}m` : `${minutes} min`
}

function DishwasherSkeleton({ settings = false }: { settings?: boolean }) {
  return <Card aria-busy="true" aria-label="Loading dishwasher" className="gap-5 p-5">
    <div aria-hidden="true" className="grid gap-4 motion-safe:animate-pulse">
      <div className="h-5 w-32 rounded bg-muted" />
      {!settings && <div className="h-11 w-44 rounded-lg bg-muted" />}
      <div className="grid grid-cols-2 gap-2">
        <div className="h-11 rounded-lg bg-muted" />
        <div className="h-11 rounded-lg bg-muted" />
      </div>
      {!settings && <div className="h-11 rounded-lg bg-muted" />}
    </div>
  </Card>
}

function QuickProgramSettings({ device, programs, onSaved }: {
  device: Device; programs: Program[]; onSaved: () => void
}) {
  const defaults = quickPrograms(programs, device.quick_programs).map(program => program.uid)
  const [draft, setDraft] = useState<[number, number]>()
  const [first, second] = draft ?? defaults
  const save = useMutation({
    mutationFn: (next: [number, number]) => invoke<Device>('set_bosch_quick_programs', {
      deviceId: device.id, programs: next,
    }),
    onSuccess: onSaved,
  })
  const valid = first !== second && [first, second].every(uid => programs.some(program => program.uid === uid))
  const changed = first !== defaults[0] || second !== defaults[1]
  if (programs.length < 2) return null

  return <Card className="gap-4 p-5">
    <form className="space-y-3" onSubmit={event => {
      event.preventDefault()
      if (valid && changed) save.mutate([first, second])
    }}>
      <fieldset className="grid min-w-0 grid-cols-2 gap-2" disabled={save.isPending}>
        <legend className="mb-3 flex items-center gap-2 text-sm font-semibold"><List size={16} />Quick programs</legend>
        <Label className="grid gap-2">Button 1
          <NativeSelect value={first} onChange={event => setDraft([Number(event.target.value), second])}>
            {programs.map(program => <NativeSelectOption key={program.uid} value={program.uid}>{programName(program.name)}</NativeSelectOption>)}
          </NativeSelect>
        </Label>
        <Label className="grid gap-2">Button 2
          <NativeSelect value={second} onChange={event => setDraft([first, Number(event.target.value)])}>
            {programs.map(program => <NativeSelectOption key={program.uid} value={program.uid}>{programName(program.name)}</NativeSelectOption>)}
          </NativeSelect>
        </Label>
      </fieldset>
      {first === second && <p className="text-sm text-muted-foreground">Choose two different programs.</p>}
      {save.error && <p role="alert" className="text-sm text-destructive">{errorText(save.error)}</p>}
      <Button variant="outline" disabled={!valid || !changed || save.isPending}><CheckCircle2 />Save quick programs</Button>
      {save.isSuccess && !changed && <p role="status" className="text-sm text-muted-foreground">Quick programs saved.</p>}
    </form>
  </Card>
}

export function BoschSettings({ device, onSaved, onCancel }: {
  device?: Device; onSaved: (device: Device) => void; onCancel?: () => void
}) {
  const [name, setName] = useState(device?.name ?? 'Bosch dishwasher')
  const [address, setAddress] = useState(device?.address ?? '')
  const [file, setFile] = useState<File>()
  const [fileInputVersion, setFileInputVersion] = useState(0)
  const save = useMutation({
    mutationFn: async () => {
      if (file && file.size > 2_000_000) throw new Error('The profile file exceeds 2 MB.')
      const profile = file ? await file.text() : undefined
      return invoke<Device>('save_bosch_dishwasher', { deviceId: device?.id, name, address, profile })
    },
    onSuccess: saved => {
      setFile(undefined)
      setFileInputVersion(version => version + 1)
      onSaved(saved)
    },
  })
  return <Card className="gap-4 p-5">
    <form className="space-y-4" onSubmit={event => { event.preventDefault(); save.mutate() }}>
      <div className="space-y-2">
        <Label htmlFor="bosch-name">Name</Label>
        <Input id="bosch-name" maxLength={80} required value={name} onChange={event => setName(event.target.value)} />
      </div>
      <div className="space-y-2">
        <Label htmlFor="bosch-address">Local IP address</Label>
        <Input id="bosch-address" placeholder="192.168.1.140" required value={address} onChange={event => setAddress(event.target.value)} />
      </div>
      <div className="space-y-2">
        <Label htmlFor="bosch-profile">{device ? 'Replace local profile' : 'Home Connect local profile'}</Label>
        <Input key={fileInputVersion} id="bosch-profile" type="file" accept=".json,application/json"
          onChange={event => setFile(event.target.files?.[0])} />
        <p className="text-sm text-muted-foreground">{file?.name ?? 'Choose the private profile JSON for this dishwasher.'}</p>
      </div>
      {save.error && <p role="alert" className="text-sm text-destructive">{errorText(save.error)}</p>}
      <div className="flex gap-2">
        {onCancel && <Button type="button" variant="outline" onClick={onCancel} disabled={save.isPending}>Back</Button>}
        <Button disabled={save.isPending || !name.trim() || !address.trim() || (!device && !file)}>
          {save.isPending ? 'Checking connection…' : device ? 'Save settings' : 'Connect dishwasher'}
        </Button>
      </div>
    </form>
  </Card>
}

export default function BoschDishwasher({ device, onUpdated, onRemove, isRemoving }: {
  device: Device; onUpdated: () => void; onRemove: () => void; isRemoving: boolean
}) {
  const [section, setSection] = useState('controls')
  const [programId, setProgramId] = useState('')
  const [showPrograms, setShowPrograms] = useState(false)
  const control = useMutation({
    mutationFn: (action: Action) => invoke<void>('bosch_dishwasher', { deviceId: device.id, action }),
    onSuccess: async () => {
      setShowPrograms(false)
      await status.refetch()
    },
  })
  const status = useQuery({
    queryKey: ['bosch-dishwasher', device.id, device.address],
    queryFn: () => invoke<Status>('bosch_dishwasher', { deviceId: device.id }),
    retry: false,
    refetchInterval: section === 'controls' && !control.isPending ? 10_000 : false,
  })
  const data = status.isError ? undefined : status.data
  const fields = data?.fields
  const state = typeof fields?.operation_state === 'string' ? fields.operation_state : undefined
  const ready = state === 'Ready'
  const doorOpen = ['Open', 'Ajar'].includes(String(fields?.door_state))
  const doorClosed = fields?.door_state === 'Closed'
  const paused = state === 'Pause' || state === 'Paused'
  const ending = state === 'Aborting'
  const delayed = state === 'DelayedStart'
  const running = ['Run', 'Running', 'Pause', 'Paused', 'DelayedStart', 'ActionRequired', 'Aborting'].includes(state ?? '')
  const failed = state === 'Error' || status.isError
  const canStart = fields?.remote_control_start_allowed === true && !doorOpen && !failed
  const busy = control.isPending || status.isFetching
  const progress = typeof fields?.program_progress === 'number' && fields.program_progress >= 0 && fields.program_progress <= 100
    ? Math.round(fields.program_progress) : undefined
  const remaining = typeof fields?.remaining_program_time === 'number' && fields.remaining_program_time >= 0
    ? duration(fields.remaining_program_time) : undefined
  const activeProgram = typeof fields?.active_program === 'string' ? fields.active_program : undefined
  const selectedProgram = typeof fields?.selected_program === 'string' ? fields.selected_program : undefined
  const shownProgram = running ? activeProgram ?? selectedProgram : selectedProgram
  const presets = quickPrograms(data?.programs ?? [], device.quick_programs)
  const program = data?.programs.find(program => String(program.uid) === programId)
  const headline = status.isError ? 'Dishwasher unavailable'
    : ({ Run: 'Washing', Running: 'Washing', Pause: 'Paused', DelayedStart: 'Scheduled',
      ActionRequired: 'Action required', Aborting: 'Stopping', Error: 'Dishwasher error', Finished: 'Cycle finished',
      Ready: doorOpen ? 'Door open' : 'Ready to wash', Inactive: doorOpen ? 'Door open' : 'Idle',
    } as Record<string, string>)[state ?? ''] ?? (doorOpen ? 'Door open' : state ? displayName(state) : 'Status unknown')
  const hue = failed ? 0 : doorOpen || paused || state === 'ActionRequired' ? 38
    : running ? 207 : ready || state === 'Finished' ? 146 : 220
  const background = `linear-gradient(112deg, hsl(${hue} 86% 52% / 0.24), hsl(${hue} 82% 52% / 0.06) 70%, transparent)`
  const StatusIcon = failed ? AlertCircle : doorOpen ? DoorOpen : paused ? Pause
    : running ? WashingMachine : ready || state === 'Finished' ? CheckCircle2 : Power
  const DoorIcon = doorOpen ? DoorOpen : DoorClosed

  function startButton(choice: Program | undefined, quick = false) {
    const Icon = quick && choice?.name === 'Eco50' ? Leaf : Play
    return <ConfirmAction title="Start the dishwasher?" description={choice ? programName(choice.name) : ''}
      label="Start program" onConfirm={() => { if (choice) control.mutate({ type: 'start', program: choice.uid }) }}>
      <Button variant={quick ? 'outline' : 'default'} className="min-h-11 w-full whitespace-normal"
        disabled={busy || !canStart || !choice}>
        <Icon />{quick && choice ? programName(choice.name) : 'Start selected program'}
      </Button>
    </ConfirmAction>
  }

  return <Tabs value={section} onValueChange={setSection} className="gap-3">
    <TabsList aria-label="Dishwasher sections" className="grid h-11 w-full grid-cols-2">
      <TabsTrigger value="controls"><WashingMachine aria-hidden="true" />Status & controls</TabsTrigger>
      <TabsTrigger value="settings"><Settings2 aria-hidden="true" />Settings</TabsTrigger>
    </TabsList>
    <TabsContent value="controls" className="space-y-3">
      {status.isPending ? <DishwasherSkeleton /> : <Card className="gap-5 p-5" style={{ backgroundImage: background }}>
        <div className="flex items-start justify-between gap-3">
          <div className="flex min-w-0 items-center gap-3">
            <span className="grid size-12 shrink-0 place-items-center rounded-xl bg-background/75"><StatusIcon size={24} /></span>
            <div className="min-w-0">
              <h2 className="text-2xl font-semibold leading-tight tracking-tight sm:text-3xl">{headline}</h2>
              {shownProgram && <p className="mt-1 text-sm text-muted-foreground">{programName(shownProgram)}</p>}
            </div>
          </div>
          <Button variant="outline" size="icon-sm" aria-label="Refresh dishwasher status"
            disabled={busy} onClick={() => void status.refetch()}><RefreshCw className={status.isFetching ? 'motion-safe:animate-spin' : ''} /></Button>
        </div>
        {status.error && <p role="alert" className="text-sm text-destructive">{errorText(status.error)}</p>}
        {running && <div className="grid gap-2">
          <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
            <div className="flex items-center gap-2"><Clock size={18} />
              <span className="text-xl font-semibold tabular-nums">{remaining ? `${remaining} ${delayed ? 'cycle time' : 'left'}` : 'Time unavailable'}</span>
            </div>
            {progress !== undefined && <span className="text-3xl font-semibold tabular-nums">{progress}%</span>}
          </div>
          {progress !== undefined && <div role="progressbar" aria-label="Wash progress" aria-valuenow={progress}
            className="h-2 overflow-hidden rounded-full bg-background/75">
            <div className="h-full rounded-full bg-primary transition-[width] motion-reduce:transition-none" style={{ width: `${progress}%` }} />
          </div>}
        </div>}
        {(doorOpen || doorClosed) && <p className="flex items-center gap-2 text-sm text-muted-foreground"><DoorIcon size={16} />Door {doorOpen ? 'open' : 'closed'}</p>}
      </Card>}
      {data && (running || data.programs.length > 0) && <Card className="gap-3 p-5">
        {running ? <>
          <ConfirmAction title="Stop the dishwasher?" description="The active wash program will be cancelled."
            label="Stop program" destructive onConfirm={() => control.mutate({ type: 'stop' })}>
            <Button className="min-h-11 w-full" variant="destructive" disabled={busy || !data.canStop || ending}>
              <Square />{ending ? 'Stopping…' : 'Stop program'}
            </Button>
          </ConfirmAction>
          {!data.canStop && <p className="text-sm text-muted-foreground">Stop this program on the dishwasher.</p>}
        </> : <>
          <div className="grid grid-cols-2 gap-2 sm:grid-cols-3">
            {presets.map(choice => <div key={choice.uid}>{startButton(choice, true)}</div>)}
            <Button variant="outline" className="col-span-2 min-h-11 whitespace-normal sm:col-span-1"
              aria-expanded={showPrograms} aria-controls="bosch-program-picker"
              onClick={() => setShowPrograms(open => !open)}><List />Other programs</Button>
          </div>
          {showPrograms && <div id="bosch-program-picker" className="grid gap-2">
            <Label htmlFor="bosch-program">Program</Label>
            <NativeSelect id="bosch-program" value={programId} onChange={event => setProgramId(event.target.value)}>
              <NativeSelectOption value="">Choose a program</NativeSelectOption>
              {data.programs.map(choice => <NativeSelectOption key={choice.uid} value={choice.uid}>{programName(choice.name)}</NativeSelectOption>)}
            </NativeSelect>
            {program && startButton(program)}
          </div>}
          {!canStart && !failed && <p className="flex items-center gap-2 text-sm text-muted-foreground">
            {doorOpen ? <DoorOpen size={16} /> : <Radio size={16} />}
            {doorOpen ? 'Close the door to start a program.' : 'Enable Remote Start on the dishwasher.'}</p>}
        </>}
        {control.error && <p role="alert" className="text-sm text-destructive">{errorText(control.error)}</p>}
        {control.isPending && <p role="status" className="text-sm text-muted-foreground">Sending command…</p>}
      </Card>}
    </TabsContent>
    <TabsContent value="settings" className="space-y-3">
      {status.isPending && <DishwasherSkeleton settings />}
      {status.isError && <p role="alert" className="text-sm text-destructive">{errorText(status.error)}</p>}
      {data && <>
        <QuickProgramSettings device={device} programs={data.programs} onSaved={onUpdated} />
        <Card className="gap-3 p-5">
          <h2 className="flex items-center gap-2 text-sm font-semibold"><Radio size={16} />Remote control</h2>
          <dl className="grid grid-cols-2 gap-3 text-sm">
            <div><dt className="text-muted-foreground">Remote Control Active</dt><dd>{remoteValue(fields?.remote_control_active)}</dd></div>
            <div><dt className="text-muted-foreground">Remote Control Start Allowed</dt><dd>{remoteValue(fields?.remote_control_start_allowed)}</dd></div>
          </dl>
        </Card>
      </>}
      <BoschSettings key={device.address + device.name} device={device} onSaved={() => { onUpdated(); void status.refetch() }} />
      <ConfirmAction title="Remove this dishwasher from Frog?" description="You can add it again with its local profile."
        label="Remove dishwasher" destructive onConfirm={onRemove}>
        <Button variant="outline" disabled={isRemoving}><Trash2 />Remove dishwasher</Button>
      </ConfirmAction>
    </TabsContent>
  </Tabs>
}

function remoteValue(value: Scalar | undefined) {
  return value === true ? 'Yes' : value === false ? 'No' : 'Unavailable'
}
