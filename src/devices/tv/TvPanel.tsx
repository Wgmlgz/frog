import RemoveDeviceButton from '../RemoveDeviceButton'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { Slider } from '@/components/ui/slider'
import { Label } from '@/components/ui/label'
import { Input } from '@/components/ui/input'
import { Card } from '@/components/ui/card'
import { Button } from '@/components/ui/button'
import { Textarea } from '@/components/ui/textarea'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { invoke } from '@/lib/frog-api'
import {
  ArrowDown, ArrowLeft, ArrowRight, ArrowUp, Bluetooth, CircleHelp,
  Home, Info, ListVideo, Minus, Plus, Power, Settings2,
  Volume2, VolumeX,
} from 'lucide-react'
import { useState } from 'react'
import { toast } from 'sonner'

type TvConfig = {
  name: string
  tv_ip: string
  tv_mac: string
  broadcast_ip: string
  preferred_bluetooth_address: string
  has_root_private_key: boolean
  has_webos_client_key: boolean
}
type ConfigField = 'name' | 'tv_ip' | 'tv_mac' | 'broadcast_ip' | 'preferred_bluetooth_address'
type AudioState = { volume: number; sound_output: string }
type Device = { name: string; address: string; state: boolean }
type Tab = 'audio' | 'remote' | 'settings'

const message = (error: unknown) => error instanceof Error ? error.message : String(error)

function Settings({ deviceId, initial, onSaved }: { deviceId: string; initial: TvConfig; onSaved: () => void }) {
  const [draft, setDraft] = useState<Partial<Pick<TvConfig, ConfigField>>>({})
  const form = { ...initial, ...draft }
  const [rootPrivateKey, setRootPrivateKey] = useState('')
  const save = useMutation({
    mutationFn: () => invoke<TvConfig>('save_config', { deviceId, config: { ...draft, root_private_key: rootPrivateKey } }),
    onSuccess: () => { setDraft({}); setRootPrivateKey(''); toast.success('TV settings saved'); onSaved() },
    onError: error => toast.error(message(error)),
  })
  const rename = useMutation({
    mutationFn: () => invoke<TvConfig>('save_config', { deviceId, config: { name: form.name.trim() } }),
    onSuccess: () => { setDraft(draft => ({ ...draft, name: undefined })); toast.success('Device renamed'); onSaved() },
    onError: error => toast.error(message(error)),
  })
  const field = (key: ConfigField, label: string, placeholder: string) => (
    <Label className="grid gap-2">
      <span className="text-xs font-medium text-foreground">{label}</span>
      <Input className="font-mono text-sm" value={form[key]} placeholder={placeholder}
        onChange={event => setDraft({ ...draft, [key]: event.target.value })} />
    </Label>
  )
  return (
    <Card className="gap-0 space-y-5 p-5">
      <Label className="grid gap-2">
        <span className="text-xs font-medium text-foreground">Device name</span>
        <div className="flex gap-2">
          <Input className="min-w-0 flex-1 text-sm" value={form.name} placeholder="Living room TV"
            onChange={event => setDraft({ ...draft, name: event.target.value })} />
          <Button variant="outline" className="px-3 text-sm" disabled={rename.isPending || !form.name.trim() || form.name.trim() === initial.name}
            onClick={() => rename.mutate()}>Rename</Button>
        </div>
      </Label>
      {field('tv_ip', 'TV IP address', '192.168.31.89')}
      {field('tv_mac', 'TV MAC address', '20-28-BC-73-B2-7A')}
      {field('broadcast_ip', 'Wake broadcast address', '192.168.31.255')}
      {field('preferred_bluetooth_address', 'Headphones Bluetooth address', 'AA:BB:CC:DD:EE:FF')}
      <Label className="grid gap-2">
        <span className="text-xs font-medium">Root SSH private key</span>
        <Textarea className="font-mono min-h-24 text-xs" value={rootPrivateKey}
          placeholder={initial.has_root_private_key ? 'Saved — leave blank to keep it' : 'Paste the OpenSSH private key'}
          onChange={event => setRootPrivateKey(event.target.value)} />
      </Label>
      <Button size="lg" className="w-full" disabled={save.isPending}
        onClick={() => save.mutate()}>Save settings</Button>
      <p className="text-xs leading-5 text-muted-foreground">The webOS pairing key is {initial.has_webos_client_key ? 'saved' : 'not yet saved'}. On first remote use, accept the TV pairing prompt once.</p>
    </Card>
  )
}

export default function TvPanel({ deviceId, onUpdated, onRemove, isRemoving }: {
  deviceId: string; onUpdated: () => void; onRemove: () => void; isRemoving: boolean
}) {
  const queryClient = useQueryClient()
  const [tab, setTab] = useState<Tab>('remote')
  const [draft, setDraft] = useState<number | null>(null)
  const config = useQuery({ queryKey: ['tv-config', deviceId], queryFn: () => invoke<TvConfig>('get_config', { deviceId }) })
  const state = useQuery({
    queryKey: ['tv-state', deviceId], queryFn: () => invoke<AudioState>('get_state', { deviceId }),
    enabled: config.data?.has_root_private_key === true && tab === 'audio',
    refetchInterval: tab === 'audio' ? 10000 : false,
  })
  const devices = useQuery({
    queryKey: ['tv-devices', deviceId], queryFn: () => invoke<Device[]>('get_paired_devices', { deviceId }),
    enabled: config.data?.has_root_private_key === true && tab === 'audio', refetchInterval: tab === 'audio' ? 15000 : false,
  })
  const action = useMutation({
    mutationFn: ({ command, args }: { command: string; args?: Record<string, unknown> }) =>
      invoke<AudioState>(command, { deviceId, ...args }),
    onSuccess: data => { queryClient.setQueryData(['tv-state', deviceId], data); setDraft(null) },
    onError: error => toast.error(message(error)),
  })
  const remote = useMutation({
    mutationFn: (button: string) => invoke<void>('remote_button', { deviceId, button }),
    onError: error => toast.error(message(error)),
  })
  const run = (command: string, args?: Record<string, unknown>) => action.mutate({ command, args })
  const send = (button: string) => remote.mutate(button)
  const pressOk = () => send('ENTER')
  const volume = draft ?? state.data?.volume ?? 0
  const connectedHeadphones = devices.data?.find(device =>
    device.address.toLowerCase() === config.data?.preferred_bluetooth_address.toLowerCase())

  return (
    <Tabs value={tab} onValueChange={value => setTab(value as Tab)} className="gap-3">
      <TabsList aria-label="TV sections" className="grid h-11 w-full grid-cols-3">
        <TabsTrigger value="audio">Audio</TabsTrigger>
        <TabsTrigger value="remote">Remote</TabsTrigger>
        <TabsTrigger value="settings">Settings</TabsTrigger>
      </TabsList>
      <TabsContent value="audio" className="space-y-2">
        {!config.data?.has_root_private_key && <p className="text-sm text-muted-foreground">Add a root SSH private key in Settings to use audio and Bluetooth controls.</p>}
        {config.data?.has_root_private_key && <div className="grid items-start gap-2 @2xl:grid-cols-2 @2xl:gap-4">
          <Card className="gap-0 p-4">
            <div className="mb-2 flex items-center justify-between">
              <span className="text-sm">Volume</span>
              <span className="font-mono text-2xl font-medium tabular-nums text-foreground">{state.data ? volume : '--'}<span className="ml-1 text-sm">%</span></span>
            </div>
            <Slider aria-label="Volume" min={0} max={100} value={[volume]}
              disabled={!state.data || action.isPending} onValueChange={([value]) => setDraft(value)}
              onValueCommit={([value]) => run('set_volume', { volume: value })} />
            <div className="grid grid-cols-2 gap-2">
              <Button variant="outline" className="flex items-center justify-center py-2" aria-label="Volume down" disabled={!state.data || action.isPending}
                onClick={() => run('set_volume', { volume: Math.max(0, volume - 1) })}><Minus size={19} /></Button>
              <Button variant="outline" className="flex items-center justify-center py-2" aria-label="Volume up" disabled={!state.data || action.isPending}
                onClick={() => run('set_volume', { volume: Math.min(100, volume + 1) })}><Plus size={19} /></Button>
            </div>
          </Card>
          <Card className="gap-0 p-4">
            <div className="grid grid-cols-3 gap-2">
              <Button variant={state.data?.sound_output === 'tv_speaker' ? 'secondary' : 'outline'} aria-pressed={state.data?.sound_output === 'tv_speaker'} className="min-h-14 min-w-0 gap-1 text-xs has-[>svg]:px-2"
                disabled={action.isPending} onClick={() => run('set_output', { output: 'tv_speaker' })}>
                <Volume2 size={18} /><span className="whitespace-normal">TV speakers</span>
              </Button>
              <Button variant={state.data?.sound_output === 'bt_soundbar' ? 'secondary' : 'outline'} aria-pressed={state.data?.sound_output === 'bt_soundbar'} className="min-h-14 min-w-0 gap-1 text-xs has-[>svg]:px-2"
                disabled={action.isPending} onClick={() => run('connect_headphones')}>
                <Bluetooth size={18} /><span className="truncate">{connectedHeadphones?.name ?? 'Bluetooth headphones'}</span>
              </Button>
              <Button variant="outline" className="min-h-14 min-w-0 px-2 text-xs" onClick={pressOk}>OK</Button>
            </div>
            <div className="mt-2 flex items-center gap-2 text-xs text-muted-foreground">
              <span className={`size-1.5 rounded-full ${connectedHeadphones?.state ? 'bg-foreground' : 'bg-muted-foreground'}`} />
              {connectedHeadphones ? connectedHeadphones.state ? 'Headphones connected' : 'Headphones paired, ready to connect' : 'Checking paired headphones…'}
            </div>
          </Card>
        </div>}

        {state.error && <p role="alert" className="flex items-center gap-2 text-sm text-destructive"><CircleHelp size={16} /> {message(state.error)}. Check Settings.</p>}
      </TabsContent>
      <TabsContent value="remote">
        <Card className="gap-0 p-4 @2xl:grid @2xl:grid-cols-[minmax(12rem,1fr)_minmax(0,1.25fr)] @2xl:gap-x-6 @2xl:p-5">
          <div className="mb-3 flex items-start justify-end @2xl:col-span-full">
            <Button variant="outline" className="p-2 text-destructive" title="Power" aria-label="Power" onClick={() => send('POWER')}><Power size={18} /></Button>
          </div>
          <div className="mb-3 grid grid-cols-3 gap-1.5">
            <RemoteButton label="Home" icon={<Home size={18} />} onClick={() => send('HOME')} />
            <RemoteButton label="Inputs" icon={<ListVideo size={18} />} onClick={() => send('INPUT_HUB')} />
            <RemoteButton label="Settings" icon={<Settings2 size={18} />} onClick={() => send('MENU')} />
          </div>
          <div className="mx-auto mb-3 grid w-44 grid-cols-3 gap-1.5 @2xl:col-start-1 @2xl:row-span-4 @2xl:row-start-2 @2xl:mb-0 @2xl:w-52 @2xl:self-center @2xl:[&_button]:min-h-12">
            <span /><RemoteButton label="Up" icon={<ArrowUp size={21} />} onClick={() => send('UP')} /><span />
            <RemoteButton label="Left" icon={<ArrowLeft size={21} />} onClick={() => send('LEFT')} />
            <Button size="lg" className="min-h-10" onClick={pressOk}>OK</Button>
            <RemoteButton label="Right" icon={<ArrowRight size={21} />} onClick={() => send('RIGHT')} />
            <span /><RemoteButton label="Down" icon={<ArrowDown size={21} />} onClick={() => send('DOWN')} /><span />
          </div>
          <div className="mb-3 grid grid-cols-3 gap-1.5">
            <RemoteButton label="Back" onClick={() => send('BACK')} />
            <RemoteButton label="Exit" onClick={() => send('EXIT')} />
            <RemoteButton label="Info" icon={<Info size={18} />} onClick={() => send('INFO')} />
          </div>
          <div className="grid grid-cols-2 gap-2 border-t border-border pt-3">
            <div className="grid grid-cols-3 gap-1.5">
              <RemoteButton label="−" title="Volume down" onClick={() => send('VOLUMEDOWN')} />
              <RemoteButton label="Mute" title="Mute" icon={<VolumeX size={18} />} onClick={() => send('MUTE')} />
              <RemoteButton label="+" title="Volume up" onClick={() => send('VOLUMEUP')} />
            </div>
            <div className="grid grid-cols-2 gap-1.5">
              <RemoteButton label="Ch −" onClick={() => send('CHANNELDOWN')} />
              <RemoteButton label="Ch +" onClick={() => send('CHANNELUP')} />
            </div>
          </div>
          <div className="mt-2 grid grid-cols-3 gap-1.5">
            <RemoteButton label="Play" onClick={() => send('PLAY')} />
            <RemoteButton label="Pause" onClick={() => send('PAUSE')} />
            <RemoteButton label="Stop" onClick={() => send('STOP')} />
          </div>
          <p className="mt-3 flex items-center gap-2 text-xs text-muted-foreground @2xl:col-span-full"><CircleHelp size={15} /> First press may show a TV pairing prompt.</p>
        </Card>
      </TabsContent>
      <TabsContent value="settings" className="space-y-3">
        {config.data && <Settings deviceId={deviceId} initial={config.data} onSaved={() => {
          void queryClient.invalidateQueries({ queryKey: ['tv-config', deviceId] })
          void queryClient.invalidateQueries({ queryKey: ['tv-state', deviceId] })
          void queryClient.invalidateQueries({ queryKey: ['tv-devices', deviceId] })
          onUpdated()
        }} />}
        {config.error && <p className="text-sm text-destructive">{message(config.error)}</p>}
        <RemoveDeviceButton description={`Remove ${config.data?.name ?? 'this TV'} from Frog.`}
          disabled={isRemoving} onRemove={onRemove} />
      </TabsContent>
    </Tabs>
  )
}

function RemoteButton({ label, title, icon, onClick }: { label: string; title?: string; icon?: React.ReactNode; onClick: () => void }) {
  return <Button variant="outline" title={title ?? label} aria-label={title ?? label} className="flex min-h-10 items-center justify-center gap-1 text-xs font-medium" onClick={onClick}>
    {icon}{icon ? <span className="sr-only">{label}</span> : label}
  </Button>
}
