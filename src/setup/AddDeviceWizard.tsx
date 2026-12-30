import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Textarea } from '@/components/ui/textarea'
import { NativeSelect, NativeSelectOption } from '@/components/ui/native-select'
import { useMutation, useQuery } from '@tanstack/react-query'
import { invoke } from '@/lib/frog-api'
import { ChevronRight, Coffee, Lightbulb, Monitor, RefreshCw, Search, Smartphone, Tv2, WashingMachine } from 'lucide-react'
import { BoschSettings } from '../devices/bosch/BoschDishwasher'
import FrogSettings from '../devices/frog/FrogSettings'
import PixelSetup from '../devices/pixel/PixelSetup'
import GateIcon from '../devices/gate/GateIcon'
import { QingpingSetup } from '../devices/qingping/QingpingPanel'
import OpenWrtSetup from '../devices/openwrt/OpenWrtSetup'
import { RobotVacuumSetup } from '../devices/robot-vacuum/RobotVacuumPanel'
import { useState } from 'react'
import { toast } from 'sonner'

import type { Device } from '../devices/types'
import XiaomiSignIn from '../accounts/XiaomiSignIn'
import { listXiaomiAccounts, xiaomiAccountsKey, type CloudDevice, type XiaomiLoginStep } from '../accounts/xiaomi'

type Candidate = { kind: 'tv' | 'xiaomi_miio' | 'polaris_kettle'; ip: string; device_id: number | null; name: string }
const candidateIcons = { tv: Tv2, xiaomi_miio: Lightbulb, polaris_kettle: Coffee }

const message = (error: unknown) => error instanceof Error ? error.message : String(error)

export default function AddDeviceWizard({ onDone, onCancel, onAddGate }: { onDone: (device: Device) => void; onCancel: () => void; onAddGate: () => void }) {
  const [addingPixel, setAddingPixel] = useState(false)
  const [addingBosch, setAddingBosch] = useState(false)
  const [addingFrog, setAddingFrog] = useState(false)
  const [addingRobot, setAddingRobot] = useState(false)
  const [addingQingping, setAddingQingping] = useState(false)
  const [addingOpenWrt, setAddingOpenWrt] = useState(false)
  const [selected, setSelected] = useState<Candidate | null>(null)
  const [name, setName] = useState('')
  const [manualIp, setManualIp] = useState('')
  const [token, setToken] = useState('')
  const [kettleShare, setKettleShare] = useState('')
  const [rootKey, setRootKey] = useState('')
  const [paired, setPaired] = useState(false)
  const [savedAccountId, setSavedAccountId] = useState('')
  const [cloudStep, setCloudStep] = useState<XiaomiLoginStep | null>(null)
  const [manualTokenOpen, setManualTokenOpen] = useState(false)
  const discovered = useQuery({ queryKey: ['setup-discovery'], queryFn: () => invoke<Candidate[]>('discover_devices'), staleTime: 0 })
  const connected = useQuery({ queryKey: ['devices'], queryFn: () => invoke<Device[]>('list_devices') })
  const accounts = useQuery({ queryKey: xiaomiAccountsKey, queryFn: listXiaomiAccounts })
  const choose = (candidate: Candidate) => {
    setSelected(candidate)
    setName(candidate.kind === 'tv' ? 'LG TV' : candidate.name)
    setPaired(false)
    setKettleShare('')
  }
  const probe = useMutation({
    mutationFn: () => invoke<Candidate>('probe_device', { ip: manualIp }),
    onSuccess: candidate => choose(candidate),
    onError: error => toast.error(message(error)),
  })
  const probeAccountDevice = useMutation({
    mutationFn: async (device: CloudDevice) => {
      if (!device.local_ip) throw new Error('Xiaomi did not provide this device’s local IP address')
      const candidate = await invoke<Candidate>('probe_device', { ip: device.local_ip })
      if (String(candidate.device_id) !== device.did) throw new Error('The address belongs to a different device')
      return candidate
    },
    onSuccess: candidate => choose(candidate),
    onError: error => toast.error(message(error)),
  })
  const pair = useMutation({
    mutationFn: () => invoke<void>('pair_new_tv', { ip: selected?.ip }),
    onSuccess: () => { setPaired(true); toast.success('TV paired') },
    onError: error => toast.error(message(error)),
  })
  const useAccount = useMutation({
    mutationFn: (userId: string) => invoke<XiaomiLoginStep>('use_xiaomi_account', { userId }),
    onSuccess: step => setCloudStep(step),
    onError: error => toast.error(message(error)),
  })
  const finish = useMutation({
    mutationFn: async (mode: 'tv' | 'cloud' | 'manual' | 'kettle') => {
      if (!selected) throw new Error('Select a device first')
      if (mode === 'tv') return invoke<Device>('finish_new_tv', { name, ip: selected.ip, rootPrivateKey: rootKey })
      if (mode === 'kettle') return invoke<Device>('add_polaris_kettle', { name, ip: selected.ip, share: kettleShare })
      if (selected.device_id === null) throw new Error('Xiaomi device ID is missing')
      if (mode === 'cloud') return invoke<Device>('finish_cloud_lamp', { name, ip: selected.ip, deviceId: selected.device_id })
      return invoke<Device>('finish_manual_lamp', { name, ip: selected.ip, deviceId: selected.device_id, token })
    },
    onSuccess: device => { toast.success(`${device.name} connected`); onDone(device) },
    onError: error => toast.error(message(error)),
  })
  const cloudMatch = cloudStep?.status === 'ready' ? cloudStep.devices.find(device => device.did === String(selected?.device_id)) : null
  const SelectedIcon = selected ? candidateIcons[selected.kind] : null

  if (addingBosch) return <BoschSettings onSaved={onDone} onCancel={() => setAddingBosch(false)} />
  if (addingPixel) return <PixelSetup onSaved={onDone} onCancel={() => setAddingPixel(false)} />
  if (addingFrog) return <FrogSettings onSaved={onDone} onCancel={() => setAddingFrog(false)} />
  if (addingQingping) return <QingpingSetup onSaved={onDone} onCancel={() => setAddingQingping(false)} />
  if (addingOpenWrt) return <OpenWrtSetup onSaved={onDone} onCancel={() => setAddingOpenWrt(false)} />
  if (addingRobot) return <RobotVacuumSetup onSaved={onDone} onCancel={() => setAddingRobot(false)} />

  return <div className="space-y-4">
    {!selected ? <>
      <Button variant="outline" className="h-auto bg-card flex w-full items-center justify-start gap-3 p-5 text-left font-semibold" onClick={onAddGate}>
        <GateIcon size={21} />Intelpark gates<ChevronRight size={18} className="ml-auto" />
      </Button>
      <Button variant="outline" className="h-auto bg-card flex w-full items-center justify-start gap-3 p-5 text-left font-semibold" onClick={() => setAddingFrog(true)}>
        <Monitor size={21} />Frog<ChevronRight size={18} className="ml-auto" />
      </Button>
      <Button variant="outline" className="h-auto bg-card flex w-full items-center justify-start gap-3 p-5 text-left font-semibold" onClick={() => setAddingPixel(true)}>
        <Smartphone size={21} />Pixel Call Server<ChevronRight size={18} className="ml-auto" />
      </Button>
      <Button variant="outline" className="h-auto bg-card flex w-full items-center justify-start gap-3 p-5 text-left font-semibold" onClick={() => setAddingOpenWrt(true)}>OpenWrt Router<ChevronRight size={18} className="ml-auto" /></Button>
      <Button variant="outline" className="h-auto bg-card flex w-full items-center justify-start gap-3 p-5 text-left font-semibold" onClick={() => setAddingRobot(true)}><WashingMachine size={21} />Mi Robot Vacuum / Mop<ChevronRight size={18} className="ml-auto" /></Button>
      <Button variant="outline" className="h-auto bg-card flex w-full items-center justify-start gap-3 p-5 text-left font-semibold" onClick={() => setAddingBosch(true)}>
        <WashingMachine size={21} />Bosch dishwasher<ChevronRight size={18} className="ml-auto" />
      </Button>
      <Button variant="outline" className="h-auto bg-card flex w-full items-center justify-start gap-3 p-5 text-left font-semibold" onClick={() => setAddingQingping(true)}>
        Qingping CO₂ monitor<ChevronRight size={18} className="ml-auto" />
      </Button>
      {!!accounts.data?.length && <Card className="gap-0 space-y-3 p-5">
        <div><h2 className="font-semibold">Saved Xiaomi account</h2>
          <p className="mt-1 text-xs text-muted-foreground">Choose an account to see its lamps, then select one to set up locally.</p></div>
        {accounts.data.map(account => <Button variant="outline" key={account.user_id} className="h-auto justify-start whitespace-normal w-full px-3 py-3 text-left text-sm"
          disabled={useAccount.isPending} onClick={() => useAccount.mutate(account.user_id)}>
          {account.username} <span className="text-xs text-muted-foreground">({account.region === 'all' ? 'all regions' : account.region})</span>
        </Button>)}
        {cloudStep?.status === 'ready' && <div className="space-y-2 border-t border-border pt-3">
          {cloudStep.devices.filter(device => ['yeelink.light.bslamp1', 'yeelink.light.color4'].includes(device.model) && device.has_token &&
            !connected.data?.some(item => item.address === device.local_ip)).map(device => {
            const local = discovered.data?.find(candidate => candidate.kind === 'xiaomi_miio' && String(candidate.device_id) === device.did)
            return <Button variant="outline" key={device.did} className="h-auto justify-start whitespace-normal w-full px-3 py-3 text-left text-sm"
              disabled={probeAccountDevice.isPending || !local && !device.local_ip}
              onClick={() => local ? choose({ ...local, name: device.name }) : probeAccountDevice.mutate(device)}>
              <span className="block font-medium">{device.name}</span>
              <span className="font-mono text-xs text-muted-foreground">{local?.ip ?? device.local_ip ?? 'No local IP'} · {device.did}</span>
            </Button>
          })}
          {!cloudStep.devices.some(device => ['yeelink.light.bslamp1', 'yeelink.light.color4'].includes(device.model) && device.has_token &&
            !connected.data?.some(item => item.address === device.local_ip)) &&
            <p className="text-xs text-muted-foreground">No unconnected supported lamps with tokens were found in this account.</p>}
        </div>}
      </Card>}
      <Card className="gap-0 p-5">
        <div className="mb-4 flex items-start justify-between gap-3">
          <div><h2 className="font-semibold">Devices on this network</h2>
            <p className="mt-1 text-xs text-muted-foreground">Select a device that Frog has found but has not connected.</p></div>
          <Button variant="outline" className="p-2.5" title="Scan again" aria-label="Scan again" disabled={discovered.isFetching}
            onClick={() => void discovered.refetch()}><RefreshCw size={17} /></Button>
        </div>
        {discovered.isFetching && <p className="text-sm text-muted-foreground">Scanning the local network…</p>}
        {discovered.error && <p className="text-sm text-destructive">{message(discovered.error)}</p>}
        <div className="space-y-2">
          {discovered.data?.map(candidate => {
            const Icon = candidateIcons[candidate.kind]
            return <Button variant="outline" key={`${candidate.kind}:${candidate.ip}`}
            className="h-auto justify-start whitespace-normal flex w-full items-center gap-3 p-3 text-left" onClick={() => choose(candidate)}>
            <Icon size={21} />
            <span className="min-w-0 flex-1"><span className="block truncate text-sm font-semibold">{candidate.name}</span>
              <span className="font-mono text-xs text-muted-foreground">{candidate.ip}{candidate.device_id ? ` · ID ${candidate.device_id}` : ''}</span></span>
          </Button>})}
        </div>
        {discovered.data?.length === 0 && !discovered.isFetching && <p className="text-sm text-muted-foreground">No unconnected devices found. You can retry or enter an address below.</p>}
      </Card>
      <Card className="gap-0 p-5">
        <h3 className="mb-2 text-sm font-semibold">Device on another subnet?</h3>
        <div className="flex gap-2"><Input className="font-mono min-w-0 flex-1 text-sm" placeholder="IP address" value={manualIp}
          onChange={event => setManualIp(event.target.value)} />
          <Button variant="outline" className="flex items-center gap-2 px-3 text-sm" disabled={probe.isPending}
            onClick={() => probe.mutate()}><Search size={17} /> Find</Button></div>
      </Card>
    </> : <>
      <Button variant="ghost" size="sm" className="text-sm text-muted-foreground hover:text-foreground" onClick={() => setSelected(null)}>← Discovered devices</Button>
      <Card className="gap-0 space-y-4 p-5">
        <div className="flex items-center gap-3">{SelectedIcon && <SelectedIcon size={22} />}
          <div><h2 className="font-semibold">{selected.name}</h2><p className="font-mono text-xs text-muted-foreground">{selected.ip}</p></div></div>
        <Label className="grid gap-2"><span className="text-xs font-medium">Name in Frog</span>
          <Input className="text-sm" value={name} onChange={event => setName(event.target.value)} /></Label>
      </Card>

      {selected.kind === 'polaris_kettle' ? <Card className="gap-0 space-y-4 p-5">
        <p className="text-sm text-muted-foreground">
          In Polaris IQ Home, open the kettle’s settings, go to Access control, and tap Share device.
          On the QR screen, tap Share again to copy the link.
        </p>
        <Label className="grid gap-2">
          <span className="text-xs font-medium">Polaris share link or device token</span>
          <Input type="password" autoComplete="off" spellCheck={false} value={kettleShare}
            onChange={event => setKettleShare(event.target.value)} />
        </Label>
        <Button size="lg" className="w-full" disabled={!kettleShare.trim() || !name.trim() || finish.isPending}
          onClick={() => finish.mutate('kettle')}>{finish.isPending ? 'Connecting over Wi-Fi…' : 'Connect kettle'}</Button>
      </Card> : selected.kind === 'tv' ? <Card className="gap-0 space-y-4 p-5">
        <div><h3 className="font-semibold">Pair this TV</h3><p className="mt-1 text-xs leading-5 text-muted-foreground">Press Pair, then accept the prompt on the TV. Frog saves the TV only after pairing succeeds.</p></div>
        <Button size="lg" className="w-full" disabled={pair.isPending} onClick={() => pair.mutate()}>
          {pair.isPending ? 'Waiting for TV approval…' : paired ? 'Pair again' : 'Pair TV'}</Button>
        <Label className="grid gap-2"><span className="text-xs font-medium">Root SSH private key (optional)</span>
          <Textarea className="font-mono min-h-24 text-xs" value={rootKey} onChange={event => setRootKey(event.target.value)}
            placeholder="Paste the private key for audio and Bluetooth controls" /></Label>
        <p className="text-xs leading-5 text-muted-foreground">Without a root key, remote buttons work; audio and Bluetooth controls need one.</p>
        <Button size="lg" className="w-full" disabled={!paired || finish.isPending}
          onClick={() => finish.mutate('tv')}>Add paired TV</Button>
      </Card> : <Card className="gap-0 space-y-4 p-5">
        <div><h3 className="font-semibold">Get this lamp’s local token</h3>
          <p className="mt-1 text-xs leading-5 text-muted-foreground">Sign in to Xiaomi to retrieve the token. Frog saves a reusable account session, but never the password. Lamp control remains local afterward.</p></div>
        {!cloudStep && <>
          <div className="space-y-2 border-b border-border pb-4">
            <Label className="grid gap-2"><span className="text-xs font-medium">Existing Xiaomi account in Frog</span>
              <NativeSelect className="text-sm" value={savedAccountId} disabled={!accounts.data?.length || useAccount.isPending}
                onChange={event => setSavedAccountId(event.target.value)}>
                <NativeSelectOption value="">{accounts.isLoading ? 'Checking saved accounts…' : accounts.data?.length ? 'Select an account' : 'No saved account yet'}</NativeSelectOption>
                {accounts.data?.map(account => <NativeSelectOption key={account.user_id} value={account.user_id}>
                  {account.username} ({account.region === 'all' ? 'all regions' : account.region})
                </NativeSelectOption>)}
              </NativeSelect></Label>
            {accounts.error && <p className="text-xs text-destructive">Could not load saved accounts: {message(accounts.error)}</p>}
            {accounts.data?.length === 0 && <p className="text-xs leading-5 text-muted-foreground">
              No Xiaomi account session is saved on this controller. Sign in below once; Frog will offer that account here for later devices.
            </p>}
            <Button variant="outline" className="w-full px-4 py-3 text-sm" disabled={!savedAccountId || useAccount.isPending}
              onClick={() => useAccount.mutate(savedAccountId)}>{useAccount.isPending ? 'Loading account…' : 'Use saved account'}</Button>
          </div>
        </>}
        <XiaomiSignIn step={cloudStep} onStep={setCloudStep} disabled={useAccount.isPending} forLamp />
        {cloudStep?.status === 'ready' && <>
          {cloudMatch ? <p className="text-sm">Xiaomi account match: <strong>{cloudMatch.name}</strong> ({cloudMatch.model}).
            {cloudMatch.has_token ? ' Token found.' : ' Xiaomi did not provide a token.'}</p>
            : <p className="text-sm text-destructive">This device ID was not found in the selected Xiaomi region. Check the region or use a token you already have.</p>}
          {cloudMatch && ['yeelink.light.bslamp1', 'yeelink.light.color4'].includes(cloudMatch.model) && cloudMatch.has_token &&
            <Button size="lg" className="w-full" disabled={finish.isPending}
              onClick={() => finish.mutate('cloud')}>{finish.isPending ? 'Testing local control…' : 'Test and add lamp'}</Button>}
          {cloudMatch && !['yeelink.light.bslamp1', 'yeelink.light.color4'].includes(cloudMatch.model) &&
            <p className="text-sm text-destructive">Frog does not yet have controls for this Xiaomi model.</p>}
          <Button variant="link" size="sm" className="h-auto p-0 text-xs" onClick={() => setCloudStep(null)}>Try another account or region</Button>
        </>}
        <Button variant="link" size="sm" className="h-auto p-0 text-xs" onClick={() => setManualTokenOpen(!manualTokenOpen)}>
          {manualTokenOpen ? 'Hide manual token entry' : 'I already have a device token'}</Button>
        {manualTokenOpen && <div className="space-y-3 border-t border-border pt-4">
          <Input className="font-mono text-sm" type="password" autoComplete="off" placeholder="32-character local token"
            value={token} onChange={event => setToken(event.target.value)} />
          <Button variant="outline" className="w-full px-4 py-3 text-sm" disabled={finish.isPending || token.length !== 32}
            onClick={() => finish.mutate('manual')}>Test and add with this token</Button>
        </div>}
      </Card>}
    </>}
    <Button variant="ghost" size="sm" className="text-sm text-muted-foreground hover:text-foreground" onClick={onCancel}>Cancel setup</Button>
  </div>
}
