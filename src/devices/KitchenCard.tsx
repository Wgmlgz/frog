import ConfirmAction from '@/components/ConfirmAction'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { useQuery } from '@tanstack/react-query'
import { ChevronRight, Coffee, Play, WashingMachine, type LucideIcon } from 'lucide-react'
import { dishwasherQuery, dishwasherSummary, programName, quickPrograms, useDishwasherCommand } from './bosch/bosch-dishwasher'
import {
  defaultKettleQuickTemperatures, kettleQuery, kettleStatusBackground, kettleTargetMax, useKettleCommand,
} from './polaris-kettle/polaris-kettle'
import type { Device } from './types'

type KitchenDeviceProps = { device: Device; onOpen: () => void }

function KitchenDeviceButton({ device, onOpen, icon: Icon, status, background, temperature }: KitchenDeviceProps & {
  icon: LucideIcon; status: string; background: string | undefined; temperature?: number | null
}) {
  return <Button variant="outline"
    className="h-auto min-h-14 w-full min-w-0 justify-start gap-2 rounded-lg px-2 py-2 text-left desktop:gap-2.5"
    style={{ backgroundImage: background }} onClick={onOpen}>
    <span className="grid size-8 shrink-0 place-items-center rounded-md bg-background/75">
      <Icon className="size-[18px]" aria-hidden="true" />
    </span>
    <span className="min-w-0 flex-1">
      <span className="block truncate font-semibold" title={device.name}>{device.name}</span>
      <span className="block truncate text-xs text-muted-foreground" aria-live="polite" title={status}>{status}</span>
    </span>
    {temperature != null &&
      <span className="shrink-0 text-xs tabular-nums desktop:text-sm">{Number(temperature.toFixed(1))} °C</span>}
    <ChevronRight className="size-3.5 text-muted-foreground" aria-hidden="true" />
  </Button>
}

function KitchenKettle({ device, onOpen }: KitchenDeviceProps) {
  const { data, isPending, isError } = useQuery(kettleQuery(device.id))
  const command = useKettleCommand(device.id)
  const status = isError ? 'Unavailable'
    : isPending ? 'Connecting…'
    : command.isPending ? 'Starting…'
    : data?.phase === 'heating' ? 'Heating'
    : data?.phase === 'holding' ? 'Keeping warm'
    : data?.phase === 'active' ? 'Running'
    : 'Idle'

  return <div className="min-w-0 space-y-1.5">
    <KitchenDeviceButton device={device} onOpen={onOpen} icon={Coffee} status={status}
      background={kettleStatusBackground(data, isError)} temperature={isError ? undefined : data?.temperature} />
    <div role="group" aria-label={`Heat water in ${device.name}`} className="grid grid-cols-2 gap-2">
      {(device.quick_temperatures ?? defaultKettleQuickTemperatures).map((target, index) => {
        const mode = target === kettleTargetMax ? 1 : 3
        const available = !!data && data.modes.includes(mode) && !data.error && !isError && !command.isPending
        return <ConfirmAction key={index} title={`Heat to ${target} °C?`}
          description={`Start heating water in ${device.name}.`} label="Start heating"
          onConfirm={() => { if (available) command.mutate({ type: 'start', mode, target }) }}>
          <Button size="sm" variant="outline" className="h-10 min-w-0 px-1 tabular-nums" disabled={!available}
            aria-label={`Heat ${device.name} to ${target} °C`}>{target} °C</Button>
        </ConfirmAction>
      })}
    </div>
  </div>
}

function KitchenDishwasher({ device, onOpen }: KitchenDeviceProps) {
  const command = useDishwasherCommand(device)
  const { data, isPending, isError, isFetching } = useQuery({
    ...dishwasherQuery(device),
    staleTime: 5_000,
    refetchInterval: command.isPending ? false : 15_000,
  })
  const available = isError ? undefined : data
  const { state, running, failed, doorOpen, canStart, headline, background, remaining } =
    dishwasherSummary(available?.fields, isError)
  const presets = running ? [] : quickPrograms(available?.programs ?? [], device.quick_programs)
  const startEnabled = canStart && !isFetching && !command.isPending
  const status = isPending ? 'Connecting…'
    : command.isPending ? 'Starting…'
    : running && remaining && state !== 'DelayedStart' ? `${headline} · ${remaining} left`
    : presets.length > 0 && !canStart && !failed && !doorOpen ? 'Enable Remote Start on dishwasher'
    : headline

  return <div className="min-w-0 space-y-1.5">
    <KitchenDeviceButton device={device} onOpen={onOpen} icon={WashingMachine}
      status={status} background={isPending ? undefined : background} />
    {presets.length > 0 && <div role="group" aria-label={`Start ${device.name}`}
      className={presets.length === 1 ? 'grid' : 'grid grid-cols-2 gap-2'}>
      {presets.map(program => {
        const label = programName(program.name)
        return <ConfirmAction key={program.uid} title="Start the dishwasher?" description={label} label="Start program"
          onConfirm={() => { if (startEnabled) command.mutate({ type: 'start', program: program.uid }) }}>
          <Button size="sm" variant="outline" className="min-h-10 min-w-0 px-2 py-1 whitespace-normal"
            disabled={!startEnabled} aria-label={`Start ${label} on ${device.name}`}>
            <Play aria-hidden="true" />{label}
          </Button>
        </ConfirmAction>
      })}
    </div>}
    {command.error && <p role="alert" className="text-xs text-destructive">
      {command.error instanceof Error ? command.error.message : String(command.error)}
    </p>}
  </div>
}

export default function KitchenCard({ devices, onOpen }: { devices: Device[]; onOpen: (id: string) => void }) {
  return <Card asChild className="min-w-0 gap-2 p-3 desktop:gap-3 desktop:p-5">
    <section aria-label="Kitchen">
      <h2 className="text-base font-semibold desktop:text-lg">Kitchen</h2>
      <div className="grid grid-cols-[repeat(auto-fit,minmax(min(100%,15rem),1fr))] items-start gap-2.5">
        {devices.map(device => {
          const Tile = device.type === 'bosch_dishwasher' ? KitchenDishwasher : KitchenKettle
          return <Tile key={device.id} device={device} onOpen={() => onOpen(device.id)} />
        })}
      </div>
    </section>
  </Card>
}
