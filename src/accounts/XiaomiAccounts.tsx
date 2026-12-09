import ConfirmAction from '@/components/ConfirmAction'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { invoke } from '@tauri-apps/api/core'
import { useState } from 'react'
import { toast } from 'sonner'
import XiaomiSignIn from './XiaomiSignIn'
import { listXiaomiAccounts, xiaomiAccountsKey, xiaomiRegions, type XiaomiAccount, type XiaomiLoginStep } from './xiaomi'

const message = (error: unknown) => error instanceof Error ? error.message : String(error)

function SavedAccount({ account }: { account: XiaomiAccount }) {
  const cache = useQueryClient()
  const check = useMutation({
    mutationFn: () => invoke<XiaomiLoginStep>('check_xiaomi_account', { userId: account.user_id }),
  })
  const remove = useMutation({
    mutationFn: () => invoke('remove_xiaomi_account', { userId: account.user_id }),
    onSuccess: () => {
      void cache.invalidateQueries({ queryKey: xiaomiAccountsKey })
      toast.success('Xiaomi session removed')
    },
    onError: error => toast.error(message(error)),
  })
  const region = xiaomiRegions[account.region as keyof typeof xiaomiRegions] ?? account.region
  return <Card asChild className="min-w-0 gap-3 p-4"><section>
    <div>
      <h2 className="break-all font-semibold">{account.username}</h2>
      <p className="mt-1 text-sm text-muted-foreground">{region}</p>
    </div>
    <div className="flex flex-wrap gap-2">
      <Button variant="outline" disabled={check.isPending || remove.isPending} onClick={() => check.mutate()}>
        {check.isPending ? 'Checking…' : 'Check session'}
      </Button>
      <ConfirmAction title="Remove Xiaomi session?" label="Remove session" destructive
        description={`Remove the saved Xiaomi sign-in for ${account.username} from this phone.`}
        onConfirm={() => remove.mutate()}>
        <Button variant="outline" className="text-destructive" disabled={remove.isPending || check.isPending}>Remove session</Button>
      </ConfirmAction>
    </div>
    {check.isError && <p role="alert" className="text-sm text-destructive">{message(check.error)}</p>}
    {check.data?.status === 'ready' && <p role="status" className="text-sm text-muted-foreground">
      Session active · {check.data.devices.length} {check.data.devices.length === 1 ? 'device' : 'devices'}
    </p>}
  </section></Card>
}

export default function XiaomiAccounts() {
  const [adding, setAdding] = useState(false)
  const [step, setStep] = useState<XiaomiLoginStep | null>(null)
  const accounts = useQuery({ queryKey: xiaomiAccountsKey, queryFn: listXiaomiAccounts })
  const updateStep = (next: XiaomiLoginStep) => {
    if (next.status === 'ready') {
      setStep(null)
      setAdding(false)
      toast.success('Xiaomi account saved')
    } else {
      setStep(next)
    }
  }

  return <div className="space-y-3">
    {accounts.isPending && <p role="status" className="text-sm text-muted-foreground">Loading saved Xiaomi accounts…</p>}
    {accounts.isError && <Card className="gap-2 p-4">
      <p role="alert" className="text-sm text-destructive">{message(accounts.error)}</p>
      <Button variant="outline" className="self-start" onClick={() => void accounts.refetch()}>Retry</Button>
    </Card>}
    {accounts.data?.map(account => <SavedAccount key={account.user_id} account={account} />)}
    {accounts.data?.length === 0 && <p className="text-sm text-muted-foreground">No Xiaomi accounts are saved in Frog.</p>}
    {adding ? <Card asChild className="space-y-3 gap-0 p-4"><section>
      <h2 className="font-semibold">Sign in to Xiaomi</h2>
      <XiaomiSignIn step={step} onStep={updateStep} />
    </section></Card> : <Button variant="outline" onClick={() => setAdding(true)}>Add Xiaomi account</Button>}
  </div>
}
