import { queryOptions, useMutation, useQueryClient } from '@tanstack/react-query'
import { invoke } from '@/lib/frog-api'
import type { Device } from '../types'

export type DishwasherStatus = {
  fields: Record<string, string | number | boolean | null>
  programs: { uid: number; name: string }[]
  canStop: boolean
}

type Action = { type: 'start'; program: number } | { type: 'stop' } | { type: 'set_option'; uid: number; value: boolean }
type Program = DishwasherStatus['programs'][number]

export function dishwasherQuery({ id: deviceId, address }: Device) {
  return queryOptions({
    queryKey: ['bosch-dishwasher', deviceId, address],
    queryFn: () => invoke<DishwasherStatus>('bosch_dishwasher', { deviceId }),
    retry: false,
  })
}

export function useDishwasherCommand(device: Device, onSuccess?: () => void) {
  const queryClient = useQueryClient()
  const { queryKey } = dishwasherQuery(device)
  return useMutation({
    mutationFn: (action: Action) => invoke<void>('bosch_dishwasher', { deviceId: device.id, action }),
    onSuccess: () => {
      onSuccess?.()
      return queryClient.invalidateQueries({ queryKey })
    },
  })
}

export function isDishwasherRunning(state: string | undefined) {
  return ['Run', 'Running', 'Pause', 'Paused', 'DelayedStart', 'ActionRequired', 'Aborting'].includes(state ?? '')
}

const displayName = (value: string) => value.replace(/([a-z])([A-Z])/g, '$1 $2').replaceAll('_', ' ')

const programNames: Record<string, string> = {
  Auto2: 'Auto', Eco50: 'Eco 50°', Intensiv70: 'Intensive 70°', Quick65: 'Quick 65°',
  NightWash: 'Night wash', MachineCare: 'Machine care',
}
export const programName = (name: string) => programNames[name] ?? displayName(name)

export function quickPrograms(programs: Program[], saved?: Device['quick_programs']) {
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

const headlines: Record<string, string> = {
  Run: 'Washing', Running: 'Washing', Pause: 'Paused', Paused: 'Paused', DelayedStart: 'Scheduled',
  ActionRequired: 'Action required', Aborting: 'Stopping', Error: 'Dishwasher error', Finished: 'Cycle finished',
}

export function dishwasherSummary(fields: DishwasherStatus['fields'] | undefined, isError: boolean) {
  const state = typeof fields?.operation_state === 'string' ? fields.operation_state : undefined
  const ready = state === 'Ready'
  const doorOpen = fields?.door_state === 'Open' || fields?.door_state === 'Ajar'
  const paused = state === 'Pause' || state === 'Paused'
  const running = isDishwasherRunning(state)
  const failed = state === 'Error' || isError
  const canStart = fields?.remote_control_start_allowed === true && !doorOpen && !failed && !running
  const headline = isError ? 'Dishwasher unavailable'
    : headlines[state ?? ''] ?? (doorOpen ? 'Door open' : ready ? 'Ready to wash' : state === 'Inactive' ? 'Idle'
      : state ? displayName(state) : 'Status unknown')
  const hue = failed ? 0 : doorOpen || paused || state === 'ActionRequired' ? 38
    : running ? 207 : ready || state === 'Finished' ? 146 : 220
  const background = `linear-gradient(112deg, hsl(${hue} 86% 52% / 0.24), hsl(${hue} 82% 52% / 0.06) 70%, transparent)`
  const seconds = fields?.remaining_program_time
  let remaining: string | undefined
  if (typeof seconds === 'number' && seconds >= 0) {
    const minutes = Math.ceil(seconds / 60)
    const hours = Math.floor(minutes / 60)
    remaining = hours ? `${hours}h ${minutes % 60}m` : `${minutes} min`
  }

  return { state, ready, doorOpen, paused, running, failed, canStart, headline, background, remaining }
}
