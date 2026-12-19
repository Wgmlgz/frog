import ConfirmAction from '@/components/ConfirmAction'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { useQuery } from '@tanstack/react-query'
import { ChevronRight, Coffee } from 'lucide-react'
import {
  defaultKettleQuickTemperatures, kettleQuery, kettleStatusBackground, kettleTargetMax, useKettleCommand,
} from './polaris-kettle/polaris-kettle'
import type { Device } from './types'

function KitchenKettle({ device, onOpen }: { device: Device; onOpen: () => void }) {
  const { data, isPending, isError } = useQuery(kettleQuery(device.id))
  const command = useKettleCommand(device.id)
  const status = isError ? 'Unavailable'
    : isPending ? 'Connecting…'
    : command.isPending ? 'Starting…'
    : data?.phase === 'heating' ? 'Heating'
    : data?.phase === 'holding' ? 'Keeping warm'
    : data?.phase === 'active' ? 'Running'
    : 'Idle'

  return <div className="min-w-0 space-y-2 desktop:space-y-3">
    <Button variant="outline"
      className="h-auto min-h-12 w-full min-w-0 justify-start gap-2 bg-card px-2 text-left desktop:min-h-20 desktop:gap-3 desktop:px-4"
      style={{ backgroundImage: kettleStatusBackground(data, isError) }} onClick={onOpen}>
      <Coffee size={18} aria-hidden="true" />
      <span className="min-w-0 flex-1">
        <span className="block truncate font-medium desktop:text-base">{device.name}</span>
        <span className="block text-xs text-muted-foreground desktop:text-sm" aria-live="polite">{status}</span>
      </span>
      {!isError && data?.temperature != null &&
        <span className="shrink-0 tabular-nums desktop:text-lg">{Number(data.temperature.toFixed(1))} °C</span>}
      <ChevronRight className="text-muted-foreground" aria-hidden="true" />
    </Button>
    <div role="group" aria-label={`Heat water in ${device.name}`} className="grid grid-cols-2 gap-2">
      {(device.quick_temperatures ?? defaultKettleQuickTemperatures).map((target, index) => {
        const mode = target === kettleTargetMax ? 1 : 3
        const available = !!data && data.modes.includes(mode) && !data.error && !isError && !command.isPending
        return <ConfirmAction key={index} title={`Heat to ${target} °C?`}
          description={`Start heating water in ${device.name}.`} label="Start heating"
          onConfirm={() => { if (available) command.mutate({ type: 'start', mode, target }) }}>
          <Button size="sm" variant="outline" className="h-10 min-w-0 px-1 tabular-nums desktop:h-12 desktop:text-sm" disabled={!available}
            aria-label={`Heat ${device.name} to ${target} °C`}>{target} °C</Button>
        </ConfirmAction>
      })}
    </div>
  </div>
}

export default function KitchenCard({ kettles, onOpen }: { kettles: Device[]; onOpen: (id: string) => void }) {
  return <Card asChild className="min-w-0 gap-2 p-3 desktop:gap-4 desktop:p-5">
    <section aria-label="Kitchen">
      <h2 className="text-base font-semibold desktop:text-lg">Kitchen</h2>
      <div className="grid gap-3 desktop:grid-cols-[repeat(auto-fit,minmax(min(100%,21rem),1fr))]">
        {kettles.map(device => <KitchenKettle key={device.id} device={device} onOpen={() => onOpen(device.id)} />)}
      </div>
    </section>
  </Card>
}
