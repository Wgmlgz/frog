import ConfirmAction from '@/components/ConfirmAction'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { useMutation } from '@tanstack/react-query'
import { Copy, Phone, RefreshCw, Video } from 'lucide-react'
import { useCallback, useState } from 'react'
import { toast } from 'sonner'
import type { Device } from '../types'
import { GateSnapshot, GateVideo } from './GateFeed'
import GateOpenButton from './GateOpenButton'
import { intelpark, message, useGate } from './intelpark'

export default function GatePanel({ device, onRemove, isRemoving, onAccount }: {
  device: Device
  onRemove: () => void; isRemoving: boolean; onAccount: () => void
}) {
  const [live, setLive] = useState(false)
  const [liveFailed, setLiveFailed] = useState(false)
  const failLive = useCallback(() => { setLive(false); setLiveFailed(true) }, [])
  const { id: deviceId, name } = device
  const gate = useGate(deviceId)
  const gatePhone = useMutation({
    mutationFn: (dial: boolean) => intelpark('gate_phone', { deviceId, dial }),
    onSuccess: (_data, dial) => { if (!dial) toast.success('Gate number copied') },
    onError: error => toast.error(message(error)),
  })
  const details = gate.data
  const liveTicket = live ? details?.stream : undefined

  return <Tabs defaultValue="controls" className="gap-4" onValueChange={() => { setLive(false); setLiveFailed(false) }}>
    <TabsList aria-label="Gate sections" className="grid h-11 w-full grid-cols-2">
      <TabsTrigger value="controls">Controls</TabsTrigger>
      <TabsTrigger value="settings">Settings</TabsTrigger>
    </TabsList>
    <TabsContent value="controls" className="items-start gap-3 data-[state=active]:grid @2xl:grid-cols-[minmax(0,2fr)_minmax(0,1fr)] @2xl:gap-4">
      <Card asChild className="gap-0 space-y-3 p-4"><section>
        <div className="relative aspect-video overflow-hidden rounded-lg bg-secondary">
          {liveTicket ? <GateVideo key={liveTicket} ticket={liveTicket} name={name} onError={failLive} /> :
            details?.snapshot ? <GateSnapshot ticket={details.snapshot} name={name} /> :
              <div role="status" className={`absolute inset-0 grid place-items-center px-4 text-center text-sm text-muted-foreground ${gate.isPending ? 'motion-safe:animate-pulse' : ''}`}>
                {gate.isPending ? 'Loading gate preview…' : details?.stream ? 'Select View live feed to start.' : 'No gate preview available'}
              </div>}
          <div className="pointer-events-none absolute inset-x-2 top-2 flex justify-end gap-2">
            {details?.stream && <Button variant="outline" className="pointer-events-auto mr-auto bg-background/95"
              onClick={() => { setLiveFailed(false); setLive(!live) }}><Video />{live ? 'Stop live feed' : 'View live feed'}</Button>}
            <Button variant="outline" size="icon" className="pointer-events-auto bg-background/95" disabled={gate.isFetching}
              aria-label="Refresh gate preview" title="Refresh gate preview" onClick={() => void gate.refetch()}>
              <RefreshCw className={gate.isFetching ? 'motion-safe:animate-spin' : undefined} />
            </Button>
          </div>
          {gate.error ? <p role="alert" className="absolute inset-x-2 top-14 rounded-md bg-background/95 px-2 py-1 text-sm text-destructive">{message(gate.error)}</p> :
            liveFailed && <p role="status" className="absolute left-2 top-14 rounded-md bg-background/95 px-2 py-1 text-sm">Live feed unavailable.</p>}
        </div>
        <GateOpenButton gate={device} disabled={!details} className="w-full" />
      </section></Card>
      <Card asChild className="min-h-38 gap-0 space-y-3 p-4"><section>
        <div>
          <h2 className="text-sm font-semibold">Gate phone number</h2>
          {gate.isPending ? <>
            <span className="sr-only" role="status">Loading gate phone number…</span>
            <div className="motion-safe:animate-pulse" aria-hidden="true">
              <div className="mt-1 h-6 w-36 rounded-md bg-muted" />
              <div className="mt-1 h-5 w-56 max-w-full rounded-md bg-muted" />
            </div>
          </> : details?.phone ? <>
            <p className="font-mono mt-1 select-all break-all text-base">{details.phone}</p>
            <p className="mt-1 text-sm text-muted-foreground">Call from a registered phone to open the gate.</p>
          </> : <p className="mt-1 text-sm text-muted-foreground">
            {gate.error ? 'Gate phone number unavailable.' : 'No phone number is assigned to this gate.'}
          </p>}
        </div>
        {gate.isPending ? <div className="flex gap-2 motion-safe:animate-pulse" aria-hidden="true">
          <div className="h-9 w-29 rounded-md bg-muted" />
          <div className="h-9 w-23 rounded-md bg-muted" />
        </div> : details?.phone && <div className="flex flex-wrap gap-2">
          <Button variant="outline" className="inline-flex items-center gap-2 px-3 py-2 text-sm" disabled={gatePhone.isPending}
            onClick={() => gatePhone.mutate(false)}><Copy size={17} />Copy number</Button>
          {details.canDial && <Button variant="outline" className="inline-flex items-center gap-2 px-3 py-2 text-sm" disabled={gatePhone.isPending}
            onClick={() => gatePhone.mutate(true)}><Phone size={17} />Call gate</Button>}
        </div>}
      </section></Card>
    </TabsContent>
    <TabsContent value="settings">
      <Card asChild className="flex-row flex-wrap gap-2 p-4"><section>
        <Button variant="outline" className="px-3 py-2 text-sm" onClick={onAccount}>Intelpark account</Button>
        <ConfirmAction title="Remove device?" label="Remove device" destructive
          description={`Remove ${name} from Frog.`} onConfirm={onRemove}>
          <Button variant="outline" className="text-destructive" disabled={isRemoving}>Remove device</Button>
        </ConfirmAction>
      </section></Card>
    </TabsContent>
  </Tabs>
}
