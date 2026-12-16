import { useEffect, useRef, useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { invoke } from '@tauri-apps/api/core'
import { BatteryCharging, MessageSquare, Phone, RefreshCw, Trash2 } from 'lucide-react'
import { toast } from 'sonner'
import ConfirmAction from '@/components/ConfirmAction'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { Textarea } from '@/components/ui/textarea'
import type { Device } from '../types'
import { openPixelAudio } from './callAudio'

type Status = { model: string; battery: number | null; charging: boolean; call: { state: string; bridge: string } }
type Sms = { id: string; number?: string; text?: string; received_at: number }
type CallAudio = Awaited<ReturnType<typeof openPixelAudio>>

export default function PixelPanel({ device, onUpdated, onRemove, isRemoving }: {
  device: Device; onUpdated: () => void; onRemove: () => void; isRemoving: boolean
}) {
  const deviceId = device.id
  const queryClient = useQueryClient()
  const [tab, setTab] = useState('controls')
  const savedAddress = device.address.split(':')[0]
  const [nameDraft, setNameDraft] = useState<string>()
  const [addressDraft, setAddressDraft] = useState<string>()
  const name = nameDraft ?? device.name
  const address = addressDraft ?? savedAddress
  const [number, setNumber] = useState('')
  const [text, setText] = useState('')
  const [microphone, setMicrophone] = useState(false)
  const [lease, setLease] = useState<string>()
  const [starting, setStarting] = useState(false)
  const [callError, setCallError] = useState('')
  const audio = useRef<CallAudio | null>(null)
  const mounted = useRef(false)
  const request = useRef<{ number: string; text: string; id: string } | null>(null)
  const status = useQuery({ queryKey: ['pixel-status', deviceId, device.address], queryFn: () => invoke<Status>('pixel_status', { deviceId }), refetchInterval: 2500 })
  const inbox = useQuery({
    queryKey: ['pixel-inbox', deviceId, device.address],
    queryFn: () => invoke<{ messages: Sms[] }>('pixel_inbox', { deviceId }),
    enabled: tab === 'sms',
    refetchInterval: 5000,
  })
  const save = useMutation({
    mutationFn: () => invoke<Device>('update_pixel', { deviceId, name: name.trim(), address: address.trim() }),
    onSuccess: updated => {
      queryClient.setQueryData<Device[]>(['devices'], devices =>
        devices?.map(item => item.id === updated.id ? updated : item))
      setNameDraft(undefined)
      setAddressDraft(undefined)
      onUpdated()
      toast.success('Pixel settings saved')
    },
  })
  const canSave = !!name.trim() && !!address.trim() && !save.isPending && !isRemoving
    && !lease && !starting && (name.trim() !== device.name || address.trim() !== savedAddress)
  const send = useMutation({
    mutationFn: async () => {
      const recipient = number.trim()
      if (!request.current || request.current.number !== recipient || request.current.text !== text) {
        request.current = { number: recipient, text, id: crypto.randomUUID() }
      }
      return invoke<{ status: string }>('pixel_send_sms', { deviceId, ...request.current })
    },
    onSuccess: reply => {
      if (reply.status === 'submitted') {
        toast.success('SMS submitted to Android')
        setText('')
        request.current = null
      } else {
        toast.error(reply.status === 'pending' ? 'Submission is uncertain. Check the recipient before retrying.' : 'Android rejected the SMS')
      }
    },
    onError: error => toast.error(String(error)),
  })

  useEffect(() => {
    mounted.current = true
    return () => { mounted.current = false }
  }, [])

  useEffect(() => {
    if (!lease) return
    const media = audio.current
    let cancelled = false
    let timer: ReturnType<typeof setTimeout>
    const poll = async () => {
      try {
        const response = await invoke<{ live: boolean; downlink: string }>('pixel_audio', {
          deviceId, lease, uplink: media?.takeUplink() ?? '',
        })
        if (cancelled) return
        if (response.live) media?.play(response.downlink)
        timer = setTimeout(() => void poll(), 65)
      } catch (error) {
        if (cancelled) return
        const current = await invoke<Status>('pixel_status', { deviceId }).catch(() => undefined)
        if (cancelled) return
        if (current?.call.bridge !== 'idle') setCallError(String(error))
        setLease(undefined)
      }
    }
    void poll()
    return () => {
      cancelled = true
      clearTimeout(timer)
      void invoke('pixel_end', { deviceId, lease }).catch(() => {})
      if (audio.current === media) audio.current = null
      void media?.close().catch(() => {})
    }
  }, [deviceId, lease])

  const arm = async () => {
    setStarting(true)
    setCallError('')
    let media: CallAudio | undefined
    try {
      media = await openPixelAudio(microphone)
      if (!mounted.current) {
        await media.close()
        return
      }
      const data = await invoke<{ lease: string }>('pixel_arm', { deviceId })
      if (!mounted.current) {
        await Promise.allSettled([media.close(), invoke('pixel_end', { deviceId, lease: data.lease })])
        return
      }
      audio.current = media
      setLease(data.lease)
    } catch (error) {
      await media?.close().catch(() => {})
      if (mounted.current) setCallError(String(error))
    } finally {
      if (mounted.current) setStarting(false)
    }
  }

  return <Tabs value={tab} onValueChange={setTab} className="gap-3">
    <TabsList aria-label="Pixel sections" className="grid h-11 w-full grid-cols-3">
      <TabsTrigger value="controls">Controls</TabsTrigger>
      <TabsTrigger value="sms">SMS</TabsTrigger>
      <TabsTrigger value="settings">Settings</TabsTrigger>
    </TabsList>
    <TabsContent value="controls" className="space-y-4">
      <Card className="gap-0 space-y-4 p-5">
        <div className="flex items-center justify-between gap-3">
          <h2 className="flex items-center gap-2 font-semibold"><BatteryCharging size={20} />Battery</h2>
          <Button size="icon-sm" variant="ghost" aria-label="Refresh Pixel status" onClick={() => void status.refetch()}><RefreshCw /></Button>
        </div>
        {status.error ? <p role="alert" className="text-sm text-destructive">{String(status.error)}</p> : status.data ? <div>
          <span className="text-2xl font-semibold tabular-nums">{status.data.battery === null ? 'Unknown' : `${status.data.battery}%`}</span>
          {status.data.charging && <span className="ml-3 text-sm text-muted-foreground">Charging</span>}
        </div> : <p className="text-sm text-muted-foreground">Reading battery…</p>}
      </Card>

      <Card className="gap-0 space-y-4 p-5">
        <div className="flex items-center justify-between gap-3">
          <h2 className="flex items-center gap-2 font-semibold"><Phone size={20} />Call</h2>
          {status.data && <span className="text-sm text-muted-foreground">
            {status.data.call.bridge === 'live' ? 'Connected'
              : status.data.call.bridge === 'waiting' ? 'Waiting for an incoming call'
              : status.data.call.state === 'ringing' ? 'Incoming call' : 'Idle'}
          </span>}
        </div>
        {callError && <p role="alert" className="text-sm text-destructive">{callError}</p>}
        {lease ? <Button variant="destructive" onClick={() => setLease(undefined)}>End call session</Button> : <>
          <Label className="flex gap-2">
            <input type="checkbox" checked={microphone} onChange={event => setMicrophone(event.target.checked)} />
            Use this device’s microphone
          </Label>
          <Button disabled={starting || save.isPending || !status.data || status.data.call.bridge !== 'idle'} onClick={() => void arm()}>
            {starting ? 'Starting…' : status.data?.call.state === 'ringing' ? 'Answer call' : 'Answer next call'}
          </Button>
        </>}
      </Card>
    </TabsContent>

    <TabsContent value="sms" className="space-y-4">
      <Card className="gap-0 space-y-4 p-5">
        <h2 className="flex items-center gap-2 font-semibold"><MessageSquare size={20} />Send SMS</h2>
        <form className="space-y-3" onSubmit={event => { event.preventDefault(); if (!send.isPending) send.mutate() }}>
          <Label className="grid gap-2">To<Input type="tel" required maxLength={21} placeholder="+1…" value={number}
            onChange={event => setNumber(event.target.value)} /></Label>
          <Label className="grid gap-2">Message<Textarea required maxLength={1000} value={text} onChange={event => setText(event.target.value)} /></Label>
          <Button disabled={!/^\+?[0-9]{3,20}$/.test(number.trim()) || !text.trim() || send.isPending}>
            {send.isPending ? 'Sending…' : 'Send SMS'}
          </Button>
        </form>
      </Card>

      <Card className="gap-0 space-y-4 p-5">
        <div className="flex items-center justify-between gap-3">
          <h2 className="font-semibold">SMS inbox</h2>
          <Button size="icon-sm" variant="ghost" aria-label="Refresh SMS inbox" onClick={() => void inbox.refetch()}><RefreshCw /></Button>
        </div>
        {inbox.error ? <p role="alert" className="text-sm text-destructive">{String(inbox.error)}</p> : inbox.data?.messages.length
          ? <ul className="divide-y divide-border">{inbox.data.messages.map(item =>
            <li key={item.id} className="py-3 first:pt-0 last:pb-0">
              <div className="flex flex-wrap justify-between gap-2 text-sm"><span className="font-semibold">{item.number ?? 'Unknown sender'}</span>
                <time className="text-xs text-muted-foreground">{new Date(item.received_at).toLocaleString()}</time></div>
              <p className="mt-1 whitespace-pre-wrap break-words text-sm">{item.text}</p>
            </li>)}</ul> : <p className="text-sm text-muted-foreground">{inbox.isPending ? 'Loading inbox…' : 'No received messages.'}</p>}
      </Card>

    </TabsContent>

    <TabsContent value="settings" className="space-y-4">
      <Card className="gap-0 p-5">
        <form className="grid gap-3" onSubmit={event => {
          event.preventDefault()
          if (canSave) save.mutate()
        }}>
          <Label className="grid gap-2">Device name
            <Input required maxLength={80} value={name} onChange={event => setNameDraft(event.target.value)} />
          </Label>
          <Label className="grid gap-2">IP address
            <Input required className="font-mono" autoComplete="off" spellCheck={false}
              value={address} onChange={event => setAddressDraft(event.target.value)} />
          </Label>
          {save.error && <p role="alert" className="text-sm text-destructive">{String(save.error)}</p>}
          <Button type="submit" className="justify-self-start" variant="outline" disabled={!canSave}>Save settings</Button>
        </form>
      </Card>
      <div className="flex justify-end">
        <ConfirmAction title="Remove this Pixel?" description={`Remove ${device.name} from Frog.`}
          label="Remove device" destructive onConfirm={onRemove}>
          <Button variant="outline" className="text-destructive" disabled={isRemoving || save.isPending}>
            <Trash2 /> Remove device
          </Button>
        </ConfirmAction>
      </div>
    </TabsContent>
  </Tabs>
}
