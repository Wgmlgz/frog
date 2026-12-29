import { useEffect, useState } from 'react'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import { useIsMutating, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { ArrowRightLeft, Check, CircleStop, Download, FileUp, Globe, KeyRound, Play, Plus, RefreshCw, RotateCw, Search, Settings, SquareTerminal, Trash2, Users } from 'lucide-react'
import { toast } from 'sonner'
import ConfirmAction from '@/components/ConfirmAction'
import { Button } from '@/components/ui/button'
import { Card, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { NativeSelect } from '@/components/ui/native-select'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { Textarea } from '@/components/ui/textarea'
import { Skeleton } from '@/components/ui/skeleton'
import { AccountsSkeleton, UsageSkeleton } from './CodexSkeleton'
import T3Export from './T3Export'
import * as cli from './api'

const pathKey = 'frog.codex.cliPath'
const queryKey = ['codex', 'overview']
const actionKey = ['codex', 'command']
type Action = { title: string; run: () => Promise<cli.CliCommandResult | void> }
type Run = (title: string, operation: Action['run']) => void
type Entry = { title: string; output: string; failed: boolean }
const message = (error: unknown) => error instanceof Error ? error.message : String(error)

export default function CodexPage({ visible }: { visible: boolean }) {
  const client = useQueryClient()
  const [path, setPath] = useState(() => localStorage.getItem(pathKey) ?? '')
  const [mode, setMode] = useState<cli.RefreshMode>('default')
  const [log, setLog] = useState<Entry[]>([])
  const [tab, setTab] = useState('accounts')
  const options = { cliPath: path }
  const busy = useIsMutating({ mutationKey: actionKey }) > 0
  const overview = useQuery({
    queryKey: [...queryKey, path, mode],
    queryFn: () => cli.getCliOverview(mode, options),
    refetchInterval: busy ? false : 30_000,
    refetchIntervalInBackground: true,
    refetchOnWindowFocus: !busy,
    staleTime: 30_000,
  })
  const { data } = overview
  const accounts = data?.accounts ?? []
  const active = accounts.find(account => account.isActive)
  const action = useMutation({
    mutationKey: actionKey,
    mutationFn: async ({ run }: Action) => {
      const result = await run()
      if (result && !result.ok) throw new Error(result.stderr || result.stdout || 'Command failed')
      return result
    },
    onMutate: ({ title }) => toast.loading(title),
    onSuccess: (result, { title }, id) => {
      const output = result ? [result.stdout, result.stderr].filter(Boolean).join('\n').trim() : ''
      setLog(entries => [{ title: result?.commandDisplay || title, output: output || 'Done', failed: false }, ...entries].slice(0, 10))
      toast.success(title + ' completed', { id })
    },
    onError: (error, { title }, id) => {
      setLog(entries => [{ title, output: message(error), failed: true }, ...entries].slice(0, 10))
      toast.error(message(error), { id })
    },
    onSettled: () => client.invalidateQueries({ queryKey }),
  })
  const run: Run = (title, operation) => {
    if (!client.isMutating({ mutationKey: actionKey })) action.mutate({ title, run: operation })
  }

  // Keep the overview subscription alive when navigating to another page.
  if (!visible) return null

  return <div className="space-y-5">
    <Card className="flex-row flex-wrap items-center gap-4 p-5">
      <div className="min-w-0 flex-1 basis-48">
        <p className="mb-1 text-xs font-medium text-muted-foreground">Active account</p>
        {overview.isLoading ? <Skeleton className="my-0.5 h-5 w-44 max-w-full" />
          : <p className="truncate font-semibold" title={active?.label}>{active?.label ?? 'None'}</p>}
      </div>
      {overview.isLoading ? <UsageSkeleton /> : active && <div className="flex flex-wrap gap-5">
        <Usage label="5h left" value={active.usage5h} />
        <Usage label="Weekly left" value={active.usageWeekly} />
      </div>}
      <div className="flex flex-wrap gap-2">
        <Button disabled={busy} variant="outline" onClick={() => run('Stop Codex', cli.stopCodexGui)}><CircleStop />Stop</Button>
        <Button disabled={busy} variant="outline" onClick={() => run('Launch Codex', cli.startCodexGui)}><Play />Launch</Button>
        <Button disabled={busy} onClick={() => run('Restart Codex', cli.restartCodexGui)}><RotateCw />Restart</Button>
      </div>
    </Card>
    <Tabs value={tab} onValueChange={setTab} className="gap-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <TabsList className="max-w-full *:px-2 @lg:*:px-4 @max-lg:[&_svg]:hidden">
          <TabsTrigger value="accounts"><Users />Accounts</TabsTrigger>
          <TabsTrigger value="add"><Plus />Add</TabsTrigger>
          <TabsTrigger value="settings"><Settings />Settings</TabsTrigger>
          <TabsTrigger value="console"><SquareTerminal />Console</TabsTrigger>
        </TabsList>
      </div>
      {overview.error && <Card role="alert" className="items-start gap-2 p-4 text-sm">
        <p className="break-all text-destructive">{message(overview.error)}</p>
        <p>Install the CLI with <code>npm install -g @loongphy/codex-auth</code> or set the executable path.</p>
        {tab !== 'settings' && <Button variant="outline" size="sm" onClick={() => setTab('settings')}>Codex settings</Button>}
      </Card>}
      <TabsContent value="accounts">
        {overview.isLoading && <AccountsSkeleton />}
        {data && <Accounts key={path} accounts={accounts} options={options} busy={busy} run={run} add={() => setTab('add')}
          mode={mode} setMode={setMode} refreshing={overview.isFetching} refresh={() => void overview.refetch()} />}
      </TabsContent>
      <TabsContent value="add"><AddAccount options={options} busy={busy} run={run} /></TabsContent>
      <TabsContent value="settings">
        <SettingsPanel data={data} options={options} busy={busy} run={run} save={value => {
          if (value) localStorage.setItem(pathKey, value)
          else localStorage.removeItem(pathKey)
          if (value === path) void overview.refetch()
          else setPath(value)
        }} />
      </TabsContent>
      <TabsContent value="console">
        <ConsolePanel options={options} busy={busy} run={run} log={log} clear={() => setLog([])} commands={data?.supportedCommands ?? []} />
      </TabsContent>
    </Tabs>
  </div>
}

function Usage({ label, value }: { label: string; value: string }) {
  const [amount, reset] = value.split(' (')
  return <div className="min-w-24 text-sm">
    <p className="text-xs text-muted-foreground">{label}</p>
    <p className="font-medium tabular-nums">{amount === '-' ? '—' : amount}</p>
    {reset && <p className="text-xs text-muted-foreground">{reset.replace(/\)$/, '')}</p>}
  </div>
}

type Panel = { options: cli.CliOptions; run: Run; busy: boolean }

function Accounts({ accounts, options, run, busy, add, mode, setMode, refreshing, refresh }: Panel & { accounts: cli.CliAccountOverview[]; add: () => void; mode: cli.RefreshMode; setMode: (mode: cli.RefreshMode) => void; refreshing: boolean; refresh: () => void }) {
  const [filter, setFilter] = useState('')
  const [selection, setSelection] = useState<string[]>([])
  const selected = selection.filter(id => accounts.some(a => a.selector === id))
  const visible = accounts.filter(a => [a.label, a.email, a.plan, a.selector].some(value => value?.toLowerCase().includes(filter.trim().toLowerCase())))
  const all = visible.length > 0 && visible.every(a => selected.includes(a.selector))
  const toggle = (ids: string[], checked: boolean) => setSelection(checked ? [...new Set([...selected, ...ids])] : selected.filter(id => !ids.includes(id)))
  if (!accounts.length) return <Card className="items-center gap-3 p-8">
    <CardTitle>No saved accounts</CardTitle>
    <Button onClick={add}><Plus />Add account</Button>
  </Card>
  return <Card className="gap-0 py-0">
    <div className="flex flex-nowrap items-center gap-3 overflow-x-auto p-4">
      <div className="relative min-w-40 flex-1">
        <Search className="absolute left-3 top-2.5 size-4 text-muted-foreground" />
        <Input aria-label="Search accounts" placeholder="Search accounts or plans" className="pl-9" value={filter} onChange={e => setFilter(e.target.value)} />
      </div>
      <Label><input type="checkbox" checked={all} disabled={busy || !visible.length} onChange={e => toggle(visible.map(a => a.selector), e.target.checked)} />All visible ({visible.length})</Label>
      <div className="ml-auto flex shrink-0 flex-nowrap items-center gap-2">
        <T3Export options={options} disabled={busy || !accounts.length} run={run} />
        <Button variant="outline" size="sm" disabled={busy || !accounts.length}
          title="Export all account credentials and open the backup folder"
          onClick={() => run('Export accounts', () => cli.exportAccounts(options))}><Download />Export all</Button>
        <NativeSelect aria-label="Usage refresh mode" className="w-28" value={mode} disabled={busy} onChange={e => setMode(e.target.value as cli.RefreshMode)}>
          <option value="default">CLI default</option><option value="api">API refresh</option><option value="skip-api">Local only</option>
        </NativeSelect>
        <Button variant="outline" size="icon-sm" aria-label="Refresh accounts" title="Refresh accounts" disabled={busy || refreshing} onClick={refresh}>
          <RefreshCw className={refreshing ? 'animate-spin' : ''} />
        </Button>
      </div>
      {selected.length > 0 && <ConfirmAction title="Remove selected accounts?" label="Remove" destructive
        description={`Remove ${selected.length} saved account(s) from this computer, including any selected outside the filter. This cannot be undone.`}
        onConfirm={() => run('Remove accounts', async () => {
          const result = await cli.removeAccounts(selected, options)
          setSelection([])
          return result
        })}>
        <Button variant="destructive" size="sm" disabled={busy}><Trash2 />Remove ({selected.length})</Button>
      </ConfirmAction>}
    </div>
    {!visible.length && <p className="p-5 text-sm text-muted-foreground">No matching accounts.</p>}
    {visible.map(a => <div key={a.index} className="flex flex-wrap items-center gap-x-5 gap-y-3 border-t p-4 @2xl:grid @2xl:grid-cols-[minmax(0,1fr)_14rem_16rem]">
      <div className="flex min-w-0 flex-1 basis-56 items-center gap-3">
        <input type="checkbox" aria-label={`Select ${a.label}`} disabled={busy} checked={selected.includes(a.selector)} onChange={e => toggle([a.selector], e.target.checked)} />
        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <span className="truncate text-sm font-semibold" title={a.email ?? a.label}>{a.label}</span>
            {a.isActive && <span className="flex shrink-0 items-center gap-1 rounded-full bg-emerald-500/10 px-2 py-0.5 text-xs font-medium text-emerald-700 dark:text-emerald-400"><Check className="size-3" />Active</span>}
          </div>
          <p className="truncate text-xs text-muted-foreground">#{a.index} · {a.plan} · {a.lastActivity}</p>
        </div>
      </div>
      <div className="flex gap-4 @2xl:w-56"><Usage label="5h left" value={a.usage5h} /><Usage label="Weekly left" value={a.usageWeekly} /></div>
      <div className="flex gap-2 @2xl:w-64 @2xl:justify-end">
        {!a.isActive && <>
          <Button size="sm" variant="outline" disabled={busy} onClick={() => run('Switch account', () => cli.switchAccount(a.selector, options))}><ArrowRightLeft />Switch</Button>
          <Button size="sm" disabled={busy} onClick={() => run('Switch and relaunch', () => cli.switchAccountAndRelaunch(a.selector, options))}><RotateCw />Switch + Relaunch</Button>
        </>}
      </div>
    </div>)}
  </Card>
}

function AddAccount({ run, busy, options }: Panel) {
  const [mode, setMode] = useState<cli.ImportMode>('file')
  const [path, setPath] = useState('')
  const [alias, setAlias] = useState('')
  const [instructions, setInstructions] = useState('')
  const [dragging, setDragging] = useState(false)
  const rebuild = mode === 'purge'
  useEffect(() => {
    if (busy || rebuild) return
    let active = true
    const listener = getCurrentWebview().onDragDropEvent(({ payload }) => {
      if (!active) return
      setDragging(payload.type === 'enter' || payload.type === 'over')
      if (payload.type !== 'drop') return
      if (payload.paths.length !== 1) {
        toast.error('Drop one file, folder, or ZIP at a time.')
        return
      }
      setPath(payload.paths[0])
    }).catch(error => {
      if (active) toast.error(message(error))
    })
    return () => {
      active = false
      void listener.then(unlisten => unlisten?.())
    }
  }, [busy, rebuild])
  const login = (device: boolean) => {
    setInstructions('')
    run(device ? 'Device login' : 'Browser login', async () => {
      try {
        await cli.startLogin(device, line => setInstructions(text => text + line + '\n'), options)
      } finally {
        setInstructions('')
      }
    })
  }
  const submit = () => run(rebuild ? 'Rebuild registry' : 'Import accounts', () =>
    cli.runImport({ mode, path, alias: rebuild ? undefined : alias }, options))
  return <div className="grid items-start gap-4 @3xl:grid-cols-2">
    <Card className="gap-4 p-5">
      <CardTitle>Sign in</CardTitle>
      <div className="flex flex-wrap gap-2">
        <Button disabled={busy} onClick={() => login(false)}><Globe />Browser login</Button>
        <Button disabled={busy} variant="outline" onClick={() => login(true)}><KeyRound />Device login</Button>
      </div>
      {instructions && <pre role="status" className="select-text whitespace-pre-wrap break-all rounded-lg bg-muted p-3 text-sm">{instructions}</pre>}
    </Card>
    <Card className="gap-4 p-5">
      <CardTitle>Import accounts</CardTitle>
      <NativeSelect aria-label="Import type" value={mode} onChange={e => setMode(e.target.value as cli.ImportMode)}>
        <option value="file">File or folder</option><option value="cpa">CPA JSON</option><option value="purge">Rebuild registry</option>
      </NativeSelect>
      {!rebuild && <label htmlFor="import-path"
        className={`flex cursor-text flex-col items-center gap-2 rounded-lg border-2 border-dashed p-5 text-center text-sm ${dragging && !busy ? 'border-primary bg-primary/10' : 'text-muted-foreground'}`}>
        <FileUp className="size-5" />
        <span>{dragging && !busy ? 'Drop to set the import path' : 'Drop a JSON file, folder, or ZIP here'}</span>
        <span className="text-xs">ZIP imports include JSON files in subfolders.</span>
      </label>}
      <Label htmlFor="import-path">{mode === 'file' ? 'File or folder path' : 'Scan path (optional)'}</Label>
      <Input id="import-path" value={path} onChange={e => setPath(e.target.value)} />
      {!rebuild && <><Label htmlFor="import-alias">Alias (optional)</Label><Input id="import-alias" value={alias} onChange={e => setAlias(e.target.value)} /></>}
      {rebuild ? <ConfirmAction title="Rebuild account registry?" label="Rebuild" destructive
        description="This replaces the local registry with accounts discovered during the scan." onConfirm={submit}>
        <Button variant="outline" disabled={busy}>Rebuild registry</Button>
      </ConfirmAction> : <Button disabled={busy || (mode === 'file' && !path.trim())} onClick={submit}>Import</Button>}
    </Card>
  </div>
}

function SettingsPanel({ data, options, run, busy, save }: Panel & { data?: cli.CliOverview; save: (path: string) => void }) {
  const [draft, setDraft] = useState(options.cliPath ?? '')
  const status = data?.status
  return <div className="grid items-start gap-4 @3xl:grid-cols-2">
    <Card className="gap-4 p-5">
      <CardTitle>Codex Auth CLI</CardTitle>
      <Label htmlFor="codex-path">Executable path</Label>
      <Input id="codex-path" placeholder="Detect automatically" spellCheck={false} value={draft} onChange={e => setDraft(e.target.value)} />
      <div className="flex gap-2">
        <Button disabled={busy} onClick={() => save(draft.trim())}>Save and test</Button>
        <Button disabled={busy} variant="outline" onClick={() => { setDraft(''); save('') }}>Reset</Button>
      </div>
      {data && <div className="break-all text-sm text-muted-foreground">
        <p>{data.version}</p><p>{data.cliPath}</p>
      </div>}
    </Card>
    {status && <Card className="gap-4 p-5">
      <CardTitle>Usage and switching</CardTitle>
      <p className="text-sm text-muted-foreground">Usage mode · {status.usageMode} &nbsp; Service · {status.serviceStatus}</p>
      {data?.supportedCommands.includes('status') ? <>
        <div className="flex flex-wrap gap-2">
          <Button variant="outline" disabled={busy} onClick={() => run('Update auto-switch', () => cli.setAutoSwitch(!status.autoSwitchEnabled, options))}>
            {status.autoSwitchEnabled ? 'Disable' : 'Enable'} auto-switch
          </Button>
          <Button variant="outline" disabled={busy} onClick={() => run('Change API mode', () => cli.setApiMode(status.usageMode !== 'api', options))}>
            {status.usageMode === 'api' ? 'Use local mode' : 'Use API mode'}
          </Button>
        </div>
        <form className="grid grid-cols-2 gap-3" key={`${status.threshold5hPercent}-${status.thresholdWeeklyPercent}`} onSubmit={e => {
          e.preventDefault()
          const form = new FormData(e.currentTarget)
          const percent = (name: string) => form.get(name) ? Number(form.get(name)) : undefined
          run('Save thresholds', () => cli.setAutoSwitchThresholds(percent('hours'), percent('weekly'), options))
        }}>
          <label className="space-y-2 text-sm">5-hour threshold (%)<Input name="hours" type="number" min={0} max={100} defaultValue={status.threshold5hPercent ?? ''} /></label>
          <label className="space-y-2 text-sm">Weekly threshold (%)<Input name="weekly" type="number" min={0} max={100} defaultValue={status.thresholdWeeklyPercent ?? ''} /></label>
          <Button className="col-span-2" disabled={busy}>Save thresholds</Button>
        </form>
      </> : <p className="text-sm text-muted-foreground">This CLI version supports per-refresh usage settings. Auto-switch settings are unavailable.</p>}
      <ConfirmAction title="Clean account files?" description="Delete stale files and backups from the local account directory." label="Clean" destructive onConfirm={() => run('Clean files', () => cli.cleanAccounts(options))}>
        <Button className="self-start" variant="outline" disabled={busy}><Trash2 />Clean stale files</Button>
      </ConfirmAction>
    </Card>}
  </div>
}

function ConsolePanel({ log, clear, commands, run, busy, options }: Panel & { log: Entry[]; clear: () => void; commands: string[] }) {
  const [command, setCommand] = useState('codex-auth list')
  return <Card className="gap-4 p-5">
    <Label htmlFor="codex-command">Run a codex-auth command on this computer</Label>
    <Textarea id="codex-command" className="font-mono" spellCheck={false} value={command} onChange={e => setCommand(e.target.value)} />
    <div className="flex flex-wrap gap-2">
      <Button disabled={busy || !command.trim()} onClick={() => run('Run command', () => cli.runRawCommand(command, options))}><Play />Run</Button>
      <Button disabled={busy} variant="outline" onClick={() => run('CLI help', () => cli.getCommandHelp(undefined, options))}>Help</Button>
      <div className="w-44">
        <NativeSelect aria-label="Command help" disabled={busy} value="" onChange={e => {
          const name = e.target.value
          run(name + ' help', () => cli.getCommandHelp(name, options))
        }}>
          <option value="" disabled>Command help</option>
          {commands.filter(name => !name.startsWith('-')).map(name => <option key={name}>{name}</option>)}
        </NativeSelect>
      </div>
      {log.length > 0 && <Button variant="ghost" className="ml-auto" onClick={clear}>Clear history</Button>}
    </div>
    {log.map((entry, index) => <details key={log.length - index} open={index === 0} className="min-w-0 border-t pt-3">
      <summary className={`cursor-pointer break-all font-mono text-sm ${entry.failed ? 'text-destructive' : ''}`}>{entry.title}</summary>
      <pre className="mt-3 max-h-96 overflow-auto rounded-lg bg-muted p-4 text-xs">{entry.output}</pre>
    </details>)}
  </Card>
}

