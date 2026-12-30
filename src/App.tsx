import { CodexSkeleton } from './codex/CodexSkeleton'
import { Skeleton } from './components/ui/skeleton'
import ConfigSyncSettings from '@/components/ConfigSyncSettings'
import { AppUpdates } from '@/components/AppUpdates'
import StartupSettings from '@/components/StartupSettings'
import ControlPathIndicator from '@/components/ControlPathIndicator'
import { useAppUpdates } from '@/lib/useAppUpdates'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { arrayMove } from '@dnd-kit/sortable'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { exit, onBackButtonPress, type OnBackButtonPressPayload } from '@tauri-apps/api/app'
import { invoke as nativeInvoke, isTauri } from '@tauri-apps/api/core'
import { invoke, setSetupExecutor } from '@/lib/frog-api'
import { DefaultDeviceExecutor, SetupExecutor } from '@/components/FrogExecutor'
import { listen } from '@tauri-apps/api/event'
import { Wind, ArrowLeft, Bot, ChevronRight, ClipboardCopy, ClipboardPaste, Coffee, SquareTerminal, House, LayoutGrid, Lightbulb, Monitor, Settings, Tv2, UserRound, Smartphone, WashingMachine } from 'lucide-react'
import GateIcon from './devices/gate/GateIcon'
import { lazy, Suspense, useEffect, useEffectEvent, useRef, useState } from 'react'
import { toast } from 'sonner'
import BedsideLampPanel from './devices/bedside-lamp/BedsideLampPanel'
import TvPanel from './devices/tv/TvPanel'
import FrogPanel from './devices/frog/FrogPanel'
import PixelPanel from './devices/pixel/PixelPanel'
import FrogApiSettings from '@/components/FrogApiSettings'
import BoschDishwasher from './devices/bosch/BoschDishwasher'
import PolarisKettlePanel from './devices/polaris-kettle/PolarisKettlePanel'
import PolarisKettleMonitor from './devices/polaris-kettle/PolarisKettleMonitor'
import QingpingPanel from './devices/qingping/QingpingPanel'
import OpenWrtPanel from './devices/openwrt/OpenWrtPanel'
import RobotVacuumPanel from './devices/robot-vacuum/RobotVacuumPanel'
import GlobalLightControls from './devices/bedside-lamp/GlobalLightControls'
import AddDeviceWizard from './setup/AddDeviceWizard'
import GatePanel from './devices/gate/GatePanel'
import GateQuickControls from './devices/gate/GateQuickControls'
import IntelparkSetup from './devices/gate/IntelparkSetup'
import IntelparkAccount from './devices/gate/IntelparkAccount'
import XiaomiAccounts from './accounts/XiaomiAccounts'
import PcTvCard from './devices/tv/PcTvCard'
import DeviceGrid from './devices/DeviceGrid'
import KitchenCard from './devices/KitchenCard'
import { gatesKey } from './devices/gate/intelpark'
import { isLamp, type Device } from './devices/types'
const message = (error: unknown) => error instanceof Error ? error.message : String(error)

const CodexPage = lazy(() => import('./codex/CodexPage'))
const desktopApp = isTauri() && !/Android|iPhone|iPad/i.test(navigator.userAgent)

const pages = [
  { id: 'main', label: 'Main', icon: House },
  { id: 'devices', label: 'Devices', icon: LayoutGrid },
  ...(desktopApp ? [{ id: 'codex', label: 'Codex', icon: SquareTerminal } as const] : []),
  { id: 'settings', label: 'Settings', icon: Settings },
] as const
type Page = (typeof pages)[number]['id']

const workspaceWidth = 'desktop:w-[calc(100%-clamp(3rem,6vw,6rem))] desktop:max-w-[100rem] desktop:justify-self-center'

function PageNavigation({ page, inDetail, onNavigate }: {
  page: Page; inDetail: boolean; onNavigate: (page: Page) => void
}) {
  return <nav aria-label="Pages" data-detail={inDetail}
    className="order-1 mb-4 data-[detail=true]:hidden desktop:sticky desktop:top-0 desktop:col-start-1 desktop:row-span-2 desktop:row-start-1 desktop:mb-0 desktop:block desktop:h-screen desktop:overflow-y-auto desktop:border-e desktop:bg-card desktop:px-4 desktop:py-6 desktop:data-[detail=true]:block">
    <div className="grid min-h-11 grid-flow-col auto-cols-fr gap-0.5 rounded-lg bg-muted p-[3px] desktop:grid-flow-row desktop:grid-cols-1 desktop:gap-1 desktop:bg-transparent desktop:p-0">
      {pages.map(({ id, label, icon: Icon }) => <button key={id} type="button" data-active={page === id}
        aria-current={page === id ? inDetail ? 'true' : 'page' : undefined} onClick={() => onNavigate(id)}
        className="flex items-center justify-center gap-2.5 rounded-md text-sm font-medium text-muted-foreground hover:text-foreground focus-visible:-outline-offset-2 focus-visible:outline-2 focus-visible:outline-ring data-[active=true]:bg-background data-[active=true]:text-foreground data-[active=true]:shadow-xs desktop:min-h-10.5 desktop:justify-start desktop:px-2.5 desktop:hover:bg-accent desktop:data-[active=true]:bg-accent desktop:data-[active=true]:font-semibold desktop:data-[active=true]:shadow-none">
        <Icon className="hidden shrink-0 desktop:block" size={18} aria-hidden="true" />
        {label}
      </button>)}
    </div>
  </nav>
}

export default function App() {
  const updates = useAppUpdates()
  const queryClient = useQueryClient()
  const [selectedId, setSelectedId] = useState<string | null>(null)
  const [mainGateId, setMainGateId] = useState<string | null>(null)
  const [deviceOrderDraft, setDeviceOrderDraft] = useState<Device[] | null>(null)
  const [adding, setAdding] = useState(false)
  const [addingGate, setAddingGate] = useState(false)
  const [accountPage, setAccountPage] = useState<'intelpark' | 'xiaomi' | null>(null)
  const [workflowExecutor, setWorkflowExecutor] = useState<string | null>(null)
  const [page, setPage] = useState<Page>('main')
  const [codexOpened, setCodexOpened] = useState(false)
  const heading = useRef<HTMLHeadingElement>(null)
  const devicesKey = ['devices'] as const
  const devices = useQuery({ queryKey: devicesKey, queryFn: () => invoke<Device[]>('list_devices') })
  const configNotices = useQuery({
    queryKey: ['device-config-notices'],
    queryFn: () => invoke<string[]>('device_config_notices'),
  })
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
      toast.success('Config changes applied')
    },
    onError: error => toast.error(message(error)),
  })
  useEffect(() => {
    if (!isTauri()) return
    const listener = listen('frog-config-replaced', () => void queryClient.invalidateQueries()).catch(() => undefined)
    return () => { void listener.then(unlisten => unlisten?.()) }
  }, [queryClient])
  const selected = devices.data?.find(device => device.id === selectedId)
  const detail = accountPage ?? (addingGate ? 'add-gates' : adding ? 'add-device' : selected?.id)
  const route = detail ?? page
  const previousRoute = useRef(route)
  useEffect(() => {
    if (previousRoute.current === route) return
    previousRoute.current = route
    heading.current?.focus({ preventScroll: true })
    window.scrollTo(0, 0)
  }, [route])
  const lamps = devices.data?.filter(isLamp) ?? []
  const gates = devices.data?.filter(device => device.type === 'gate') ?? []
  const kitchen = devices.data?.filter(device => device.type === 'polaris_kettle' || device.type === 'bosch_dishwasher') ?? []
  const tv = devices.data?.find(device => device.type === 'tv')
  const pc = devices.data?.find(device => device.type === 'frog' && device.can_wake)
  const hasGroups = (tv && pc) || lamps.length > 0 || gates.length > 0 || kitchen.length > 0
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
  const navigate = (next: Page) => {
    if (adding || accountPage === 'xiaomi') void invoke('cancel_device_setup')
    setAccountPage(null)
    setSelectedId(null)
    setAddingGate(false)
    setAdding(false)
    if (next === 'codex') setCodexOpened(true)
    setPage(next)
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

  const pageTitle = pages.find(item => item.id === page)?.label
  const title = accountPage === 'intelpark' ? 'Intelpark' : accountPage === 'xiaomi' ? 'Xiaomi accounts'
    : addingGate ? 'Add gates' : selected ? selected.name : adding ? 'Add device' : pageTitle
  const showCodex = page === 'codex' && !detail
  const wide = detail ? !!selected && !accountPage : page !== 'settings'
  const intelparkPage = accountPage === 'intelpark' || addingGate || selected?.type === 'gate'

  return <div className="min-h-screen px-2.5 pt-[max(1rem,calc(env(safe-area-inset-top,0px)-20px))] pb-[calc(1rem+env(safe-area-inset-bottom,0px))] desktop:p-0">
    {devices.data?.filter(device => device.type === 'polaris_kettle').map(device =>
      <PolarisKettleMonitor key={device.id} deviceId={device.id} selected={device.id === selectedId} />)}
    <div className="mx-auto grid max-w-[560px] desktop:min-h-screen desktop:max-w-none desktop:grid-cols-[clamp(11rem,18vw,14rem)_minmax(0,1fr)] desktop:grid-rows-[auto_1fr]">
      <PageNavigation page={page} inDetail={!!detail} onNavigate={navigate} />
      <header className={`mb-3 flex min-h-17 min-w-0 items-center gap-3 desktop:col-start-2 desktop:row-start-1 desktop:mt-6 desktop:mb-4 ${workspaceWidth}`}>
        {(selected || adding || accountPage) && <Button variant="outline" size="icon-lg" aria-label="Go back" onClick={back}><ArrowLeft /></Button>}
        {(selected || accountPage || addingGate) && <div className="flex size-11 shrink-0 items-center justify-center rounded-lg bg-secondary">
          {selected?.type === 'gate' || accountPage === 'intelpark' || addingGate ? <GateIcon size={22} /> : accountPage === 'xiaomi' ? <UserRound size={22} /> : selected?.type === 'tv' ? <Tv2 size={22} /> : selected?.type === 'frog' ? <Monitor size={22} /> : selected?.type === 'pixel' ? <Smartphone size={22} /> : selected?.type === 'polaris_kettle' ? <Coffee size={22} /> : selected?.type === 'bosch_dishwasher' ? <WashingMachine size={22} /> : selected?.type === 'robot_vacuum' ? <Bot size={22} /> : selected?.type === 'qingping' ? <Wind size={22} /> : <Lightbulb size={22} />}
        </div>}
        <div className="min-w-0 flex-1">
          {!detail && <p className="text-[11px] font-bold uppercase tracking-[.22em] text-muted-foreground desktop:hidden">Frog</p>}
          <h1 ref={heading} id="page-title" tabIndex={-1} className="truncate text-2xl font-semibold tracking-tight outline-none desktop:text-3xl/none">{title}</h1>
          {selected && !accountPage && <p className="font-mono truncate text-[11px] text-muted-foreground">{selected.address}</p>}
        </div>
        {!intelparkPage && page !== 'codex' && <ControlPathIndicator target={accountPage || adding
          ? { type: 'workflow', executor: workflowExecutor }
          : { type: 'device_controls' }} />}
      </header>

      <main className={`@container order-2 min-w-0 desktop:col-start-2 desktop:row-start-2 desktop:pb-8 ${workspaceWidth}`} aria-labelledby="page-title">
      <div className={wide ? undefined : 'desktop:max-w-2xl'}>
      {codexOpened && <Suspense fallback={showCodex && <CodexSkeleton />}>
        <CodexPage visible={showCodex} />
      </Suspense>}
      {!detail && page !== 'settings' && page !== 'codex' && !!configNotices.data?.length && <details className="mb-4 rounded-lg border bg-card px-4 py-3 text-sm">
        <summary className="cursor-pointer font-medium">
          Skipped {configNotices.data.length} device {configNotices.data.length === 1 ? 'entry' : 'entries'} in Frog config
        </summary>
        <ul className="mt-2 list-disc space-y-1 ps-5 text-muted-foreground">
          {configNotices.data.map((notice, index) => <li key={index}>{notice}</li>)}
        </ul>
      </details>}
      {!intelparkPage && (accountPage || adding) && <SetupExecutor executor={workflowExecutor} onChange={executor => {
        if (adding) void invoke('cancel_device_setup')
        setSetupExecutor(executor)
        setWorkflowExecutor(executor)
        void queryClient.invalidateQueries()
      }} />}
      {accountPage === 'intelpark' ? <IntelparkAccount key={workflowExecutor} /> : accountPage === 'xiaomi' ? <XiaomiAccounts key={workflowExecutor} /> : selected ? <>
        {selected.type === 'tv' ? <TvPanel key={selected.id} deviceId={selected.id} onUpdated={refresh} onRemove={removeSelected} isRemoving={remove.isPending} />
          : selected.type === 'frog' ? <FrogPanel key={selected.id} device={selected} onUpdated={refresh} onRemove={removeSelected} isRemoving={remove.isPending} />
          : selected.type === 'pixel' ? <PixelPanel key={selected.id} device={selected} onUpdated={refresh} onRemove={removeSelected} isRemoving={remove.isPending} />
          : selected.type === 'gate' ? <GatePanel key={selected.id} device={selected} onRemove={removeSelected} isRemoving={remove.isPending} onAccount={openAccount} />
          : selected.type === 'bosch_dishwasher' ? <BoschDishwasher key={selected.id} device={selected} onUpdated={refresh} onRemove={removeSelected} isRemoving={remove.isPending} />
          : selected.type === 'qingping' ? <QingpingPanel key={selected.id} device={selected} onUpdated={refresh} onRemove={removeSelected} isRemoving={remove.isPending} />
          : selected.type === 'openwrt' ? <OpenWrtPanel key={selected.id} device={selected} onUpdated={refresh} onRemove={removeSelected} isRemoving={remove.isPending} />
          : selected.type === 'robot_vacuum' ? <RobotVacuumPanel key={selected.id} device={selected} onUpdated={refresh} onRemove={removeSelected} isRemoving={remove.isPending} />
          : selected.type === 'polaris_kettle' ? <PolarisKettlePanel key={selected.id} device={selected}
            onUpdated={changes => {
              queryClient.setQueryData<Device[]>(devicesKey, items =>
                items?.map(item => item.id === selected.id ? { ...item, ...changes } : item))
              refresh()
            }}
            onRemove={removeSelected} isRemoving={remove.isPending} />
          : <BedsideLampPanel key={selected.id} deviceId={selected.id} onUpdated={refresh} onRemove={removeSelected} isRemoving={remove.isPending} />}
      </> : addingGate ? <IntelparkSetup key={workflowExecutor} onAccount={openAccount} onDone={added => {
        refresh()
        setAdding(false)
        setAddingGate(false)
        if (added.length === 1) setSelectedId(added[0].id)
      }} /> : adding ? <AddDeviceWizard key={workflowExecutor} onAddGate={() => setAddingGate(true)} onDone={device => { refresh(); setAdding(false); setSelectedId(device.id); void invoke('cancel_device_setup') }}
        onCancel={() => { setAdding(false); void invoke('cancel_device_setup') }} /> : page === 'main' ? <>
          {devices.error && <p className="mb-4 text-sm text-destructive">{message(devices.error)}</p>}
          {devices.isLoading && <div role="status" className="grid gap-3 @2xl:grid-cols-2 desktop:gap-5">
            <span className="sr-only">Loading saved devices…</span>
            {[0, 1].map(index => <div key={index} className="space-y-4 rounded-xl border bg-card p-5">
              <Skeleton className="h-5 w-32" />
              <Skeleton className="h-4 w-2/3" />
              <Skeleton className="h-10 w-full" />
            </div>)}
          </div>}
          {devices.isSuccess && !hasGroups && <div className="flex flex-wrap items-center gap-3">
            <p className="text-sm text-muted-foreground">Add a light, gate, kettle, or dishwasher to see it here.</p>
            <Button variant="outline" onClick={() => navigate('devices')}>Go to Devices</Button>
          </div>}
          <div className="flex flex-wrap items-start gap-3 *:min-w-0 *:basis-full *:grow min-[33.75rem]:*:basis-[calc((100%-0.75rem)/2)] desktop:items-stretch desktop:gap-5 desktop:*:basis-96">
            {lamps.length > 0 && <GlobalLightControls lamps={lamps} />}
            {tv && pc && <PcTvCard key={pc.id + tv.id} pc={pc} tv={tv} onOpen={setSelectedId} />}
            {gates.length > 0 && <GateQuickControls gates={gates} selectedId={mainGateId} onSelect={setMainGateId}
              onDetails={setSelectedId} />}
            {kitchen.length > 0 && <KitchenCard devices={kitchen} onOpen={setSelectedId} />}
          </div>
        </> : page === 'codex' ? null : page === 'devices' ? <>
          {devices.error && <p className="mb-4 text-sm text-destructive">{message(devices.error)}</p>}
          <DeviceGrid devices={deviceOrderDraft ?? devices.data ?? []} sorting={deviceOrderDraft !== null}
            onOpen={setSelectedId} onAdd={() => setAdding(true)} onReorder={reorderDevice} />
        </> : <div className="space-y-3">
          <AppUpdates updates={updates} />
          <StartupSettings />
          <FrogApiSettings />
          <ConfigSyncSettings />
          <DefaultDeviceExecutor />
          {isTauri() && /Android/i.test(navigator.userAgent) && <Button variant="outline"
            className="h-auto bg-card flex w-full items-center justify-start gap-3 p-5 text-left text-sm font-semibold"
            onClick={() => void nativeInvoke('open_pixel_host_settings').catch(error => toast.error(message(error)))}>
            <Smartphone size={20} />Pixel Call Server<ChevronRight size={18} className="ml-auto" />
          </Button>}
          <Button variant="outline" className="h-auto bg-card flex w-full items-center justify-start gap-3 p-5 text-left text-sm font-semibold" onClick={openAccount}>
            <GateIcon size={20} />Intelpark account<ChevronRight size={18} className="ml-auto" />
          </Button>
          <Button variant="outline" className="h-auto bg-card flex w-full items-center justify-start gap-3 p-5 text-left text-sm font-semibold"
            onClick={() => setAccountPage('xiaomi')}>
            <UserRound size={20} />Xiaomi accounts<ChevronRight size={18} className="ml-auto" />
          </Button>
          <Card className="gap-0 p-5">
            <h2 className="mb-3 text-sm font-semibold">Config backup</h2>
            <div className="grid gap-2 min-[440px]:grid-cols-2">
              <Button variant="outline" size="lg" disabled={exportConfig.isPending}
                onClick={() => exportConfig.mutate()}><ClipboardCopy size={17} /> Export to clipboard</Button>
              <Button variant="outline" size="lg" disabled={importConfig.isPending}
                onClick={() => importConfig.mutate()}><ClipboardPaste size={17} /> Import from clipboard</Button>
            </div>
            <p className="mt-3 text-xs leading-5 text-muted-foreground">Backups include credentials. Importing a full backup replaces the saved configuration.</p>
          </Card>
        </div>}
      </div>
      </main>
    </div>
  </div>
}
