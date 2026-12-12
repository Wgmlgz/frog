import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import type { useAppUpdates } from '@/lib/useAppUpdates'

const errorMessage = (error: unknown) => error instanceof Error ? error.message : String(error)

export function AppUpdates({ updates }: { updates: ReturnType<typeof useAppUpdates> }) {
  const { native, automatic, changeAutomatic, installed, check, available, download } = updates
  if (!native) return null

  const checked = check.data?.status
  const status = download.isPending ? 'Downloading update…'
    : check.isFetching ? 'Checking GitHub for updates…'
    : check.isError ? errorMessage(check.error)
    : checked === 'unsupported' ? 'Updates are unavailable on this platform.'
    : available ? `Version ${available} is available.`
    : checked === 'up_to_date' ? 'Frog is up to date.' : ''
  const downloadForVersion = download.variables === available

  return <Card className="gap-3 p-5">
    <div>
      <h2 className="text-sm font-semibold">App updates</h2>
      {installed.data && <p className="mt-1 text-xs text-muted-foreground">Installed version {installed.data}</p>}
    </div>
    <label className="flex cursor-pointer items-center justify-between gap-3 text-sm">
      Check for updates automatically
      <input type="checkbox" role="switch" checked={automatic}
        onChange={event => changeAutomatic(event.currentTarget.checked)}
        className="peer sr-only" />
      <span aria-hidden="true"
        className="relative h-6 w-10 shrink-0 rounded-full bg-muted-foreground/50 transition-colors after:absolute after:start-1 after:top-1 after:size-4 after:rounded-full after:bg-background after:transition-transform peer-checked:bg-primary peer-checked:after:translate-x-4 peer-focus-visible:outline-2 peer-focus-visible:outline-offset-2 peer-focus-visible:outline-ring" />
    </label>
    <div className="flex flex-wrap gap-2">
      <Button variant="outline" disabled={check.isFetching || download.isPending}
        onClick={() => { download.reset(); void check.refetch({ cancelRefetch: false }) }}>Check for updates</Button>
      {available && <Button disabled={check.isFetching || check.isError || download.isPending}
        onClick={() => download.mutate(available)}>
        {downloadForVersion && download.data === 'permission_required' ? 'Continue installation' : 'Download update'}
      </Button>}
    </div>
    <div aria-live="polite" className="space-y-1 text-xs text-muted-foreground empty:hidden">
      {status && <p className={check.isError ? 'text-destructive' : undefined}>{status}</p>}
      {downloadForVersion && download.isError && <p className="text-destructive">{errorMessage(download.error)}</p>}
      {downloadForVersion && download.data === 'permission_required' &&
        <p>Allow installs from Frog in Android settings, then return here and continue.</p>}
      {downloadForVersion && download.data === 'downloaded' &&
        <p>Open the downloaded installer in Downloads / Frog Updates.</p>}
    </div>
  </Card>
}
