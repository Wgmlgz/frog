import ConfirmAction from '@/components/ConfirmAction'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { arrayMove } from '@dnd-kit/sortable'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { exit, onBackButtonPress, type OnBackButtonPressPayload } from '@tauri-apps/api/app'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { ArrowLeft, ChevronRight, ClipboardCopy, ClipboardPaste, Coffee, Lightbulb, Tv2, UserRound } from 'lucide-react'
import GateIcon from './devices/gate/GateIcon'
import { useEffect, useEffectEvent, useState } from 'react'
import { toast } from 'sonner'
import BedsideLampPanel from './devices/bedside-lamp/BedsideLampPanel'
import TvPanel from './devices/tv/TvPanel'
import PolarisKettlePanel from './devices/polaris-kettle/PolarisKettlePanel'
import PolarisKettleMonitor from './devices/polaris-kettle/PolarisKettleMonitor'
import GlobalLightControls from './devices/bedside-lamp/GlobalLightControls'
import AddDeviceWizard from './setup/AddDeviceWizard'
import GatePanel from './devices/gate/GatePanel'
import GateQuickControls from './devices/gate/GateQuickControls'
import IntelparkSetup from './devices/gate/IntelparkSetup'
import IntelparkAccount from './devices/gate/IntelparkAccount'
import XiaomiAccounts from './accounts/XiaomiAccounts'
import DeviceGrid from './devices/DeviceGrid'
import KitchenCard from './devices/KitchenCard'
import { gatesKey } from './devices/gate/intelpark'
import { isLamp, type Device } from './devices/types'
const message = (error: unknown) => error instanceof Error ? error.message : String(error)

export default function App() {
  const queryClient = useQueryClient()
  const [selectedId, setSelectedId] = useState<string | null>(null)
  const [mainGateId, setMainGateId] = useState<string | null>(null)
  const [deviceOrderDraft, setDeviceOrderDraft] = useState<Device[] | null>(null)
  const [adding, setAdding] = useState(false)
  const [addingGate, setAddingGate] = useState(false)
  const [accountPage, setAccountPage] = useState<'intelpark' | 'xiaomi' | null>(null)
  const [page, setPage] = useState<'main' | 'devices' | 'settings'>('main')
  const devicesKey = ['devices'] as const
  const devices = useQuery({ queryKey: devicesKey, queryFn: () => invoke<Device[]>('list_devices') })
  const refresh = () => void queryClient.invalidateQueries({ queryKey: devicesKey })
  const reorder = useMutation({
    mutationFn: ({ deviceId, targetId }: { deviceId: string; targetId: string }) =>
      invoke<Device[]>('reorder_device', { deviceId, targetId }),
    onMutate: () => queryClient.cancelQueries({ queryKey: devicesKey }),
    onSuccess: updated => queryClient.setQueryData(devicesKey, updated),
    onError: error => {
      refresh()
      toast.error(message(error))
    },
    onSettled: () => setDeviceOrderDraft(null),
  })
  const remove = useMutation({
    mutationFn: (deviceId: string) => invoke<void>('remove_device', { deviceId }),
    onSuccess: () => {
      setSelectedId(null)
      refresh()
      void queryClient.invalidateQueries({ queryKey: gatesKey })
      toast.success('Device removed')
    },
    onError: error => toast.error(message(error)),
  })
  const exportConfig = useMutation({
    mutationFn: () => invoke<void>('export_config_to_clipboard'),
    onSuccess: () => toast.success('Complete config copied to clipboard'),
    onError: error => toast.error(message(error)),
  })
  const importConfig = useMutation({
    mutationFn: () => invoke<Device[]>('import_config_from_clipboard'),
    onSuccess: () => {
      setSelectedId(null)
      setAdding(false)
      void queryClient.invalidateQueries()
      toast.success('Config imported from clipboard')
    },
    onError: error => toast.error(message(error)),
  })
  const selected = devices.data?.find(device => device.id === selectedId)
  const gates = devices.data?.filter(device => device.type === 'gate') ?? []
  const reorderDevice = (deviceId: string, targetId: string) => {
    const order = devices.data
    if (!order || reorder.isPending || deviceOrderDraft) return
    const from = order.findIndex(device => device.id === deviceId)
    const to = order.findIndex(device => device.id === targetId)
    if (from < 0 || to < 0) return
    setDeviceOrderDraft(arrayMove(order, from, to))
    reorder.mutate({ deviceId, targetId })
  }
  const openAccount = () => setAccountPage('intelpark')
  const back = () => {
    if (accountPage) {
      if (accountPage === 'xiaomi') void invoke('cancel_device_setup')
      setAccountPage(null)
      return
    }
    if (addingGate) { setAddingGate(false); return }
    setSelectedId(null)
    setAdding(false)
    void invoke('cancel_device_setup')
  }
  const handleAndroidBack = useEffectEvent(({ canGoBack }: OnBackButtonPressPayload) => {
    if (document.querySelector('[role="alertdialog"][data-state="open"]')) {
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))
    } else if (selected || adding || accountPage) {
      back()
    } else if (page !== 'main') {
      setPage('main')
    } else if (canGoBack) {
      window.history.back()
    } else {
      void exit(0).catch(error => toast.error(message(error)))
    }
  })
  useEffect(() => {
    if (!isTauri() || !/Android/i.test(navigator.userAgent)) return
    const listener = onBackButtonPress(payload => handleAndroidBack(payload))
      .catch(error => { console.error('Could not register Android Back listener', error) })
    return () => { void listener.then(handle => handle?.unregister()) }
  }, [])
  const removeSelected = () => {
    if (selected) remove.mutate(selected.id)
  }

  return <main className="app-shell px-2.5 py-4">
    {devices.data?.filter(device => device.type === 'polaris_kettle').map(device =>
      <PolarisKettleMonitor key={device.id} deviceId={device.id} selected={device.id === selectedId} />)}
    <div className="mx-auto max-w-[560px]">
      <header className="app-header flex items-center gap-3">
        {(selected || adding || accountPage) && <Button variant="outline" size="icon-lg" aria-label="Go back" onClick={back}><ArrowLeft /></Button>}
        {(selected || accountPage || addingGate) && <div className="flex size-11 shrink-0 items-center justify-center rounded-lg border bg-secondary">
          {selected?.type === 'gate' || accountPage === 'intelpark' || addingGate ? <GateIcon size={22} /> : accountPage === 'xiaomi' ? <UserRound size={22} /> : selected?.type === 'tv' ? <Tv2 size={22} /> : selected?.type === 'polaris_kettle' ? <Coffee size={22} /> : <Lightbulb size={22} />}
        </div>}
        <div className="min-w-0 flex-1">
          {!selected && !adding && !accountPage && <p className="text-[11px] font-bold uppercase tracking-[.22em] text-muted-foreground">Frog</p>}
          <h1 className="truncate text-2xl font-semibold tracking-tight">{accountPage === 'intelpark' ? 'Intelpark' : accountPage === 'xiaomi' ? 'Xiaomi accounts' : addingGate ? 'Add gates' : selected ? selected.name : adding ? 'Add device' : page === 'main' ? 'Main' : page === 'devices' ? 'Devices' : 'Settings'}</h1>
          {selected && !accountPage && <p className="font-mono truncate text-[11px] text-muted-foreground">{selected.address}</p>}
        </div>
      </header>

      {accountPage === 'intelpark' ? <IntelparkAccount /> : accountPage === 'xiaomi' ? <XiaomiAccounts /> : selected ? <>
        {selected.type === 'tv' ? <TvPanel key={selected.id} deviceId={selected.id} onUpdated={refresh} onRemove={removeSelected} isRemoving={remove.isPending} />
          : selected.type === 'gate' ? <GatePanel key={selected.id} device={selected} onRemove={removeSelected} isRemoving={remove.isPending} onAccount={openAccount} />
          : selected.type === 'polaris_kettle' ? <PolarisKettlePanel key={selected.id} device={selected}
            onRenamed={updated => queryClient.setQueryData<Device[]>(devicesKey, items =>
              items?.map(item => item.id === updated.id ? updated : item))}
            onRemove={removeSelected} isRemoving={remove.isPending} />
          : <BedsideLampPanel key={selected.id} deviceId={selected.id} onUpdated={refresh} onRemove={removeSelected} isRemoving={remove.isPending} />}
      </> : addingGate ? <IntelparkSetup onAccount={openAccount} onDone={added => {
        refresh()
        setAdding(false)
        setAddingGate(false)
        if (added.length === 1) setSelectedId(added[0].id)
      }} /> : adding ? <AddDeviceWizard onAddGate={() => setAddingGate(true)} onDone={device => { refresh(); setAdding(false); setSelectedId(device.id); void invoke('cancel_device_setup') }}
        onCancel={() => { setAdding(false); void invoke('cancel_device_setup') }} /> : <Tabs value={page} onValueChange={value => setPage(value as typeof page)} className="gap-4">
        <TabsList aria-label="Pages" className="grid h-11 w-full grid-cols-3">
          <TabsTrigger value="main">Main</TabsTrigger>
          <TabsTrigger value="devices">Devices</TabsTrigger>
          <TabsTrigger value="settings">Settings</TabsTrigger>
        </TabsList>
        <TabsContent value="main">
          {devices.error && <p className="mb-4 text-sm text-destructive">{message(devices.error)}</p>}
          <div className="grid items-start gap-3 min-[540px]:grid-cols-2">
            <GlobalLightControls lamps={devices.data?.filter(isLamp) ?? []} loading={devices.isLoading} />
            <GateQuickControls gates={gates} loading={devices.isLoading} selectedId={mainGateId} onSelect={setMainGateId}
              onDetails={setSelectedId} onAdd={() => { setAdding(true); setAddingGate(true) }} />
            <KitchenCard kettles={devices.data?.filter(device => device.type === 'polaris_kettle') ?? []} onOpen={setSelectedId} />
          </div>
        </TabsContent>
        <TabsContent value="devices">
          {devices.error && <p className="mb-4 text-sm text-destructive">{message(devices.error)}</p>}
          <DeviceGrid devices={deviceOrderDraft ?? devices.data ?? []} sorting={deviceOrderDraft !== null}
            onOpen={setSelectedId} onAdd={() => setAdding(true)} onReorder={reorderDevice} />
        </TabsContent>
        <TabsContent value="settings" className="space-y-3">
          <Button variant="outline" className="h-auto bg-card flex w-full items-center justify-start gap-3 p-5 text-left text-sm font-semibold" onClick={openAccount}>
            <GateIcon size={20} />Intelpark account<ChevronRight size={18} className="ml-auto" />
          </Button>
          <Button variant="outline" className="h-auto bg-card flex w-full items-center justify-start gap-3 p-5 text-left text-sm font-semibold"
            onClick={() => setAccountPage('xiaomi')}>
            <UserRound size={20} />Xiaomi accounts<ChevronRight size={18} className="ml-auto" />
          </Button>
          <Card className="gap-0 p-5">
            <h2 className="mb-3 text-sm font-semibold">Move to another controller</h2>
            <div className="grid gap-2 min-[440px]:grid-cols-2">
              <Button variant="outline" size="lg" disabled={exportConfig.isPending}
                onClick={() => exportConfig.mutate()}><ClipboardCopy size={17} /> Export to clipboard</Button>
              <ConfirmAction title="Import controller config?" label="Import config" destructive
                description="This replaces all devices and credentials with the config on your clipboard." onConfirm={() => importConfig.mutate()}>
                <Button variant="outline" size="lg" disabled={importConfig.isPending}><ClipboardPaste size={17} /> Import from clipboard</Button>
              </ConfirmAction>
            </div>
            <p className="mt-3 text-xs leading-5 text-muted-foreground">The exported TOML includes device tokens, Xiaomi and Intelpark account sessions, pairing keys, and SSH private keys. Clear your clipboard after transferring it.</p>
          </Card>
        </TabsContent>
      </Tabs>}
    </div>
  </main>
}
