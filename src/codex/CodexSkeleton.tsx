import { Card } from '@/components/ui/card'
import { Skeleton } from '@/components/ui/skeleton'

export function UsageSkeleton() {
  return <div className="flex gap-4">
    {['5h', 'weekly'].map(period => <div key={period} className="grid w-24 gap-1.5 py-0.5">
      <Skeleton className="h-2.5 w-14" />
      <Skeleton className="h-4 w-10" />
      <Skeleton className="h-2.5 w-full" />
    </div>)}
  </div>
}

export function AccountsSkeleton() {
  return <Card className="gap-0 py-0" role="status">
    <span className="sr-only">Loading Codex accounts…</span>
    <div className="flex items-center gap-3 p-4">
      <Skeleton className="h-9 flex-1" />
      <Skeleton className="h-4 w-24" />
    </div>
    {['w-4/5', 'w-3/5', 'w-2/3'].map((width, index) =>
      <div key={width} className="flex flex-wrap items-center gap-x-5 gap-y-3 border-t p-4 @2xl:grid @2xl:grid-cols-[minmax(0,1fr)_14rem_16rem]">
        <div className="flex min-w-0 flex-1 basis-56 items-center gap-3">
          <Skeleton className="size-4" />
          <div className="max-w-72 flex-1 space-y-2">
            <Skeleton className={`h-3.5 ${width}`} />
            <Skeleton className="h-3 w-1/2" />
          </div>
        </div>
        <UsageSkeleton />
        {index > 0 && <div className="flex gap-2 justify-self-end">
          <Skeleton className="h-8 w-20" />
          <Skeleton className="h-8 w-40" />
        </div>}
      </div>)}
  </Card>
}

export function CodexSkeleton() {
  return <div className="space-y-5">
    <Card className="flex-row flex-wrap items-center gap-4 p-5">
      <div className="flex-1 basis-48 space-y-2">
        <Skeleton className="h-3 w-24" />
        <Skeleton className="h-5 w-44" />
      </div>
      <UsageSkeleton />
      <Skeleton className="h-9 w-72 max-w-full" />
    </Card>
    <div className="flex flex-wrap justify-between gap-3">
      <Skeleton className="h-9 w-96 max-w-full" />
      <Skeleton className="h-9 w-72 max-w-full" />
    </div>
    <AccountsSkeleton />
  </div>
}
