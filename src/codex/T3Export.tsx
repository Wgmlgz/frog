import { useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { BookOpen, Copy, ExternalLink, FolderOpen, Upload } from 'lucide-react'
import { toast } from 'sonner'
import ConfirmAction from '@/components/ConfirmAction'
import { Button } from '@/components/ui/button'
import {
  AlertDialog, AlertDialogCancel, AlertDialogContent, AlertDialogDescription,
  AlertDialogFooter, AlertDialogHeader, AlertDialogTitle,
} from '@/components/ui/alert-dialog'
import * as cli from './api'

const setupKey = ['codex', 't3-setup']

function CopyField({ label, value }: { label: string; value: string }) {
  async function copy() {
    try {
      await navigator.clipboard.writeText(value)
      toast.success(label + ' copied')
    } catch {
      toast.error('Clipboard unavailable. Select and copy the text manually.')
    }
  }
  return <div className="flex items-center gap-2">
    <div className="min-w-0 flex-1">
      <p className="text-xs text-muted-foreground">{label}</p>
      <code className="select-all break-all text-xs">{value}</code>
    </div>
    <Button size="icon" variant="outline" aria-label={'Copy ' + label} title={'Copy ' + label} onClick={copy}><Copy /></Button>
  </div>
}

function Instructions({ setup, fresh }: { setup: cli.T3Setup; fresh: boolean }) {
  const separator = setup.root.includes('\\') ? '\\' : '/'
  const count = setup.accounts.length
  function open(folder: boolean) {
    void cli.openT3(folder).catch(error => toast.error(String(error)))
  }
  return <AlertDialogContent className="max-h-[90dvh] grid-rows-[auto_minmax(0,1fr)_auto] data-[size=default]:sm:max-w-xl">
    <AlertDialogHeader>
      <AlertDialogTitle>{fresh ? `Exported ${count} account${count === 1 ? '' : 's'} for T3 Code` : 'T3 Code setup'}</AlertDialogTitle>
      <AlertDialogDescription>
        On this computer, open Settings → Providers → Add provider in T3 Code.
        Choose Codex CLI for each missing account and use the same config folder for all of them.
      </AlertDialogDescription>
    </AlertDialogHeader>
    <div className="min-w-0 space-y-4 overflow-y-auto pr-2 text-sm">
      <div className="rounded-lg bg-muted p-3"><CopyField label="Shared config folder" value={setup.config} /></div>
      <p className="text-muted-foreground">Changes reflect the last two Frog exports. Frog can’t see which providers you’ve configured in T3 Code.</p>
      {setup.removed.length > 0 && <div className="rounded-lg border p-3">
        <p className="font-medium">Removed from the export</p>
        <p>Remove these providers in T3 Code if they’re still listed.</p>
        {setup.removed.map((name, i) => <p className="break-all" key={i}>{name}</p>)}
      </div>}
      {setup.accounts.map((account, i) => <section key={account.folder} className="space-y-2 border-t pt-3">
        <div className="flex items-center gap-2 font-medium">
          Account {i + 1}
          {account.added && <span className="rounded-full bg-primary/10 px-2 py-0.5 text-xs text-primary">New in export</span>}
        </div>
        <CopyField label="Provider name" value={account.name} />
        <CopyField label="Account folder" value={setup.root + separator + account.folder} />
      </section>)}
      <p className="border-t pt-3 text-muted-foreground">Already set up? Reopen T3 Code and verify each login in Providers. If a session has expired, sign in again.</p>
    </div>
    <AlertDialogFooter className="flex-wrap">
      <Button variant="outline" onClick={() => open(true)}><FolderOpen />Open folder</Button>
      <Button variant="outline" onClick={() => open(false)}><ExternalLink />Open T3 Code</Button>
      <AlertDialogCancel variant="default">Done</AlertDialogCancel>
    </AlertDialogFooter>
  </AlertDialogContent>
}

export default function T3Export({ options, disabled, run }: {
  options: cli.CliOptions
  disabled: boolean
  run: (title: string, operation: () => Promise<void>) => void
}) {
  const client = useQueryClient()
  const { data, error, isLoading } = useQuery({ queryKey: setupKey, queryFn: cli.getT3Setup, retry: false })
  const [dialog, setDialog] = useState<'fresh' | 'saved' | null>(null)
  function rebuild() {
    run('T3 Code export', async () => {
      const setup = await cli.exportT3(options)
      client.setQueryData(setupKey, setup)
      setDialog('fresh')
    })
  }
  return <div className="flex items-center gap-1">
    <ConfirmAction title={data ? 'Rebuild T3 accounts?' : 'Export accounts for T3 Code?'}
      description="Quit T3 Code first. Frog saves local copies of all account credentials in ~/.codex-accounts and replaces its previous copies, including any newer logins in those folders. Removed accounts lose their exported credentials. You may need to sign in again."
      label={data ? 'Rebuild' : 'Export'} onConfirm={rebuild}>
      <Button variant="outline" disabled={disabled || isLoading} title={data ? 'Rebuild T3 accounts' : 'Export for T3 Code'}>
        <Upload />{data ? 'Rebuild T3' : 'Export T3'}
      </Button>
    </ConfirmAction>
    {error && <span className="text-xs text-destructive">{String(error)}</span>}
    {data && <>
      <Button size="icon" variant="ghost" aria-label="View T3 setup instructions" title="View T3 setup instructions" onClick={() => setDialog('saved')}><BookOpen /></Button>
      <AlertDialog open={dialog !== null} onOpenChange={open => { if (!open) setDialog(null) }}>
        <Instructions setup={data} fresh={dialog === 'fresh'} />
      </AlertDialog>
    </>}
  </div>
}
