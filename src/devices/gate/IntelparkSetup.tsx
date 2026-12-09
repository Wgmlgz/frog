import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { RefreshCw } from 'lucide-react'
import GateIcon from './GateIcon'
import { useState, type FormEvent } from 'react'
import { toast } from 'sonner'
import type { Device } from '../types'
import { accountKey, gatesKey, intelpark, message } from './intelpark'

export function IntelparkSignIn() {
  const cache = useQueryClient()
  const [phone, setPhone] = useState('')
  const [code, setCode] = useState('')
  const [smsPhone, setSmsPhone] = useState('')
  const send = useMutation({
    mutationFn: (number: string) => intelpark('request_code', { phone: number }),
    onSuccess: (_result, number) => setSmsPhone(number),
    onError: error => toast.error(message(error)),
  })
  const login = useMutation({
    mutationFn: () => intelpark('login', { phone, code }),
    onSuccess: () => { void cache.invalidateQueries({ queryKey: ['intelpark'] }); toast.success('Signed in to Intelpark') },
    onError: error => toast.error(message(error)),
  })
  const canLogin = phone === smsPhone && send.isSuccess

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (canLogin) login.mutate()
    else send.mutate(phone)
  }

  return <Card asChild className="gap-0 space-y-3 p-4"><form onSubmit={submit}>
    <h2 className="font-semibold">Sign in to Intelpark</h2>
    <Label className="grid gap-2 text-sm">
      <span>Phone number</span>
      <Input type="tel" autoComplete="tel" placeholder="+7 (999) 123-45-67" required
        maxLength={48} value={phone} onChange={event => { setPhone(event.target.value); setCode('') }} />
    </Label>
    {canLogin && <>
      <p className="text-sm text-muted-foreground" role="status">{send.data || 'Enter the SMS code from Intelpark.'}</p>
      <Label className="grid gap-2 text-sm">
        <span>SMS code</span>
        <Input inputMode="numeric" autoComplete="one-time-code" pattern="[0-9]{1,12}" required
          maxLength={12} value={code} onChange={event => setCode(event.target.value)} />
      </Label>
    </>}
    <div className="flex flex-wrap gap-2">
      <Button variant="outline" type="submit" disabled={send.isPending || login.isPending}>
        {send.isPending ? 'Sending SMS…' : login.isPending ? 'Signing in…' : canLogin ? 'Sign in' : 'Send SMS code'}
      </Button>
      {canLogin && <Button variant="outline" type="button" disabled={send.isPending || login.isPending}
        onClick={() => send.mutate(phone)}>Resend code</Button>}
    </div>
  </form></Card>
}

export default function IntelparkSetup({ onDone, onAccount }: { onDone: (devices: Device[]) => void; onAccount: () => void }) {
  const cache = useQueryClient()
  const account = useQuery({ queryKey: accountKey, queryFn: () => intelpark('account'), retry: false })
  const gates = useQuery({ queryKey: gatesKey, queryFn: () => intelpark('gates'), enabled: Boolean(account.data?.phone), retry: false })
  const add = useMutation({
    mutationFn: (gateIds: number[]) => intelpark('add_gates', { gateIds }),
    onSuccess: devices => {
      void cache.invalidateQueries({ queryKey: gatesKey })
      if (devices.length) toast.success(devices.length === 1 ? `Added ${devices[0].name}` : `Added ${devices.length} gates`)
      onDone(devices)
    },
    onError: error => toast.error(message(error)),
  })
  if (account.error) return <p role="alert" className="text-sm text-destructive">{message(account.error)}</p>
  if (!account.data) return <p role="status" className="text-sm">Loading account…</p>
  if (!account.data.phone) return <IntelparkSignIn />

  const available = gates.data?.filter(gate => !gate.deviceId) ?? []
  return <Card asChild className="gap-0 space-y-3 p-4"><section>
    <div className="flex flex-wrap items-center justify-between gap-2">
      <h2 className="font-semibold">Assigned gates</h2>
      <Button variant="outline" disabled={gates.isFetching} onClick={() => void gates.refetch()}>
        <RefreshCw size={17} />Refresh
      </Button>
    </div>
    {gates.isPending && <p role="status" className="text-sm">Loading gates…</p>}
    {gates.error && <p role="alert" className="text-sm text-destructive">{message(gates.error)}</p>}
    {gates.data?.length === 0 && <p className="text-sm text-muted-foreground">No gates assigned to this account.</p>}
    <div className="space-y-2">
      {gates.data?.map(gate => <Button variant="outline" key={gate.gateId} className="h-auto justify-start whitespace-normal flex w-full items-center gap-3 p-3 text-left"
        disabled={Boolean(gate.deviceId) || add.isPending} onClick={() => add.mutate([gate.gateId])}>
        <GateIcon size={20} className="shrink-0" />
        <span className="min-w-0 flex-1">
          <span className="block break-words text-sm font-semibold">{gate.name}</span>
          <span className="block text-xs text-muted-foreground">{gate.property}</span>
        </span>
        <span className="text-xs">{gate.deviceId ? 'Added' : 'Add'}</span>
      </Button>)}
    </div>
    <div className="flex flex-wrap gap-2">
      {available.length > 1 && <Button variant="outline" disabled={add.isPending} onClick={() => add.mutate(available.map(gate => gate.gateId))}>Add all gates</Button>}
      <Button variant="outline" onClick={onAccount}>Manage account</Button>
    </div>
  </section></Card>
}
