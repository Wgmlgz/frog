import ConfirmAction from '@/components/ConfirmAction'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { NativeSelect, NativeSelectOption } from '@/components/ui/native-select'
import { Label } from '@/components/ui/label'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState, type FormEvent } from 'react'
import { toast } from 'sonner'
import { IntelparkSignIn } from './IntelparkSetup'
import { accountKey, intelpark, message, type PassDetails, type Property } from './intelpark'

function QueryError({ error, retry }: { error: unknown; retry: () => void }) {
  return <div className="flex flex-wrap items-center gap-2">
    <p role="alert" className="text-sm text-destructive">{message(error)}</p>
    <Button variant="outline" onClick={retry}>Retry</Button>
  </div>
}

function AccountSettings({ phone, properties }: { phone: string; properties: Property[] }) {
  const cache = useQueryClient()
  const check = useMutation({
    mutationFn: () => intelpark('check_account'),
    onSuccess: valid => valid ? toast.success('Intelpark session is valid') : toast.error('Intelpark session expired. Sign in again.'),
    onError: error => toast.error(message(error)),
  })
  const logout = useMutation({
    mutationFn: () => intelpark('logout'),
    onSuccess: () => {
      cache.removeQueries({ queryKey: ['intelpark'], type: 'inactive' })
      cache.setQueryData(accountKey, { phone: null })
      void cache.invalidateQueries({ queryKey: ['intelpark'] })
      toast.success('Signed out of Intelpark')
    },
    onError: error => toast.error(message(error)),
  })
  const push = useMutation({
    mutationFn: (token: string) => intelpark('register_push', { token: token.trim() }),
    onSuccess: () => toast.success('Intelpark accepted the Firebase token'),
    onError: error => toast.error(message(error)),
  })
  return <>
    <Card asChild className="gap-0 space-y-3 p-4"><section>
      <h2 className="font-semibold">Signed in as +{phone}</h2>
      <div className="flex flex-wrap gap-2">
        <Button variant="outline" disabled={check.isPending || logout.isPending} onClick={() => check.mutate()}>Check session</Button>
        <ConfirmAction title="Sign out of Intelpark?" label="Sign out"
          description="This ends the Intelpark session on this device." onConfirm={() => logout.mutate()}>
          <Button variant="outline" disabled={logout.isPending}>Sign out</Button>
        </ConfirmAction>
      </div>
    </section></Card>
    <Card asChild className="gap-0 space-y-3 p-4"><section>
      <h2 className="font-semibold">Properties</h2>
      {properties.length ? <ul className="divide-y divide-border">
        {properties.map(property => <li key={property.id} className="flex flex-wrap items-center justify-between gap-2 py-2 text-sm">
          <span className="font-medium">{property.name}</span>
          {property.balance != null && <span className="text-muted-foreground">Balance {property.balance}</span>}
        </li>)}
      </ul> : <p className="text-sm text-muted-foreground">No properties found.</p>}
    </section></Card>
    <Card asChild className="gap-0 space-y-3 p-4"><form onSubmit={event => {
      event.preventDefault()
      const form = event.currentTarget
      push.mutate(String(new FormData(form).get('token')), { onSuccess: () => form.reset() })
    }}>
      <Label className="grid gap-2 text-sm">
        <span className="font-semibold">Firebase registration token</span>
        <Input name="token" autoComplete="off" maxLength={4096} required />
      </Label>
      <Button variant="outline" disabled={push.isPending}>Register token</Button>
    </form></Card>
  </>
}

function PassForm({ properties, onSaved }: { properties: Property[]; onSaved: () => void }) {
  const [propertyId, setPropertyId] = useState('')
  const property = properties.find(item => String(item.id) === propertyId) ?? properties[0]
  const now = new Date()
  const today = new Date(now.getTime() - now.getTimezoneOffset() * 60000).toISOString().slice(0, 10)
  const create = useMutation({
    mutationFn: (details: PassDetails) => intelpark('create_pass', { details }),
    onSuccess: () => { onSaved(); toast.success('Guest pass created') },
    onError: error => toast.error(message(error)),
  })

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const form = event.currentTarget
    const values = new FormData(form)
    create.mutate({
      objectId: Number(property.id), amount: Number(values.get('amount')),
      from: String(values.get('from')), to: String(values.get('to')),
      phone: String(values.get('phone') ?? ''), carNumber: String(values.get('plate') ?? ''),
    }, { onSuccess: () => form.reset() })
  }

  if (!property) return <p className="text-sm text-muted-foreground">A linked property is required to create a guest pass.</p>
  return <form className="space-y-3" onSubmit={submit}>
    <Label className="grid gap-2 text-sm">
      <span>Property</span>
      <NativeSelect value={String(property.id)} onChange={event => setPropertyId(event.target.value)}>
        {properties.map(item => <NativeSelectOption value={item.id} key={item.id}>{item.name}</NativeSelectOption>)}
      </NativeSelect>
    </Label>
    {property.addPassNote && <p className="text-sm text-muted-foreground">{property.addPassNote}</p>}
    <div className="grid grid-cols-2 gap-2">
      <Label className="min-w-0 grid gap-2 text-sm"><span>Starts</span><Input type="date" name="from" defaultValue={today} required /></Label>
      <Label className="min-w-0 grid gap-2 text-sm"><span>Ends</span><Input type="date" name="to" defaultValue={today} required /></Label>
    </div>
    <Label className="grid gap-2 text-sm"><span>Number of uses</span><Input type="number" name="amount" min={1} defaultValue={1} required /></Label>
    <Label className="grid gap-2 text-sm"><span>Guest phone (optional)</span><Input type="tel" name="phone" maxLength={48} /></Label>
    {Number(property.carNumberPassAllowed) === 1 && <Label className="grid gap-2 text-sm">
      <span>License plate (optional)</span><Input name="plate" maxLength={16} autoComplete="off" />
    </Label>}
    <Button variant="outline" disabled={create.isPending}>{create.isPending ? 'Creating pass…' : 'Create guest pass'}</Button>
  </form>
}

function GuestPasses({ properties }: { properties: Property[] }) {
  const passes = useQuery({ queryKey: ['intelpark', 'passes'], queryFn: () => intelpark('passes'), retry: false })
  const refresh = () => void passes.refetch()
  const remove = useMutation({
    mutationFn: (id: number) => intelpark('delete_pass', { id }),
    onSuccess: () => { refresh(); toast.success('Guest pass deleted') },
    onError: error => toast.error(message(error)),
  })
  const share = useMutation({
    mutationFn: async (text: string) => {
      if (navigator.canShare?.({ text })) {
        await navigator.share({ text })
      } else {
        await intelpark('copy_pass', { text })
        toast.success('Guest pass copied')
      }
    },
    onError: error => { if (!(error instanceof DOMException && error.name === 'AbortError')) toast.error(message(error)) },
  })
  return <>
    <Card asChild className="gap-0 space-y-3 p-4"><section>
      <h2 className="font-semibold">Create a pass</h2>
      <PassForm properties={properties} onSaved={refresh} />
    </section></Card>
    <Card asChild className="gap-0 space-y-3 p-4"><section>
      <div className="flex items-center justify-between gap-2">
        <h2 className="font-semibold">Issued passes</h2>
        <Button variant="outline" disabled={passes.isFetching} onClick={refresh}>Refresh</Button>
      </div>
      {passes.error && <QueryError error={passes.error} retry={refresh} />}
      {passes.isPending && <p role="status" className="text-sm">Loading passes…</p>}
      {passes.data?.length === 0 && <p className="text-sm text-muted-foreground">No guest passes.</p>}
      <ul className="divide-y divide-border">
        {passes.data?.map(pass => <li key={pass.id} className="space-y-2 py-3">
          <p className="font-medium">{pass.objectName || 'Guest pass'} {pass.code && <span className="font-mono ml-2">{pass.code}</span>}</p>
          <p className="text-sm text-muted-foreground">
            {[pass.from && `${pass.from} to ${pass.to || pass.from}`, pass.phone, pass.carNumber, pass.note].filter(Boolean).join(' · ')}
          </p>
          <div className="flex flex-wrap gap-2">
            {pass.smsTemplate && <Button variant="outline" disabled={share.isPending} onClick={() => share.mutate(pass.smsTemplate!)}>Share pass</Button>}
            <ConfirmAction title="Delete guest pass?" label="Delete pass" destructive
              description="This deletes the guest pass from Intelpark." onConfirm={() => remove.mutate(Number(pass.id))}>
              <Button variant="outline" disabled={remove.isPending}>Delete pass</Button>
            </ConfirmAction>
          </div>
        </li>)}
      </ul>
    </section></Card>
  </>
}

function Notifications() {
  const notices = useQuery({ queryKey: ['intelpark', 'notifications'], queryFn: () => intelpark('notifications'), retry: false })
  const refresh = () => void notices.refetch()
  const update = useMutation({
    mutationFn: ({ id, read }: { id: string; read: boolean }) => intelpark('update_notification', { id, read }),
    onSuccess: refresh,
    onError: error => toast.error(message(error)),
  })
  return <Card asChild className="gap-0 space-y-3 p-4"><section>
    <div className="flex items-center justify-between gap-2">
      <h2 className="font-semibold">Notifications</h2>
      <Button variant="outline" disabled={notices.isFetching} onClick={refresh}>Refresh</Button>
    </div>
    {notices.error && <QueryError error={notices.error} retry={refresh} />}
    {notices.isPending && <p role="status" className="text-sm">Loading notifications…</p>}
    {notices.data?.length === 0 && <p className="text-sm text-muted-foreground">No notifications.</p>}
    <ul className="divide-y divide-border">
      {notices.data?.map(notice => {
        const viewed = [true, 1, '1'].includes(notice.viewed ?? false)
        const id = String(notice.notificationId)
        return <li key={id} className="space-y-2 py-3">
          <h3 className="font-medium">{notice.title || 'Notification'} {!viewed && <span className="ml-1 text-xs text-muted-foreground">Unread</span>}</h3>
          {(notice.objectName || notice.created) && <p className="text-xs text-muted-foreground">{[notice.objectName, notice.created].filter(Boolean).join(' · ')}</p>}
          {notice.notification && <p className="whitespace-pre-line break-words text-sm">{notice.notification}</p>}
          <div className="flex flex-wrap gap-2">
            {!viewed && <Button variant="outline" disabled={update.isPending} onClick={() => update.mutate({ id, read: true })}>Mark read</Button>}
            <ConfirmAction title="Delete notification?" label="Delete" destructive
              description="This deletes the notification from Intelpark." onConfirm={() => update.mutate({ id, read: false })}>
              <Button variant="outline" disabled={update.isPending}>Delete</Button>
            </ConfirmAction>
          </div>
        </li>
      })}
    </ul>
  </section></Card>
}

function SignedIn({ phone }: { phone: string }) {
  const properties = useQuery({ queryKey: ['intelpark', 'properties'], queryFn: () => intelpark('properties'), retry: false })
  const propertyStatus = <>
    {properties.error && <QueryError error={properties.error} retry={() => void properties.refetch()} />}
    {properties.isPending && <p role="status" className="text-sm">Loading properties…</p>}
  </>

  return <Tabs defaultValue="account" className="gap-3">
    <TabsList aria-label="Intelpark sections" className="grid h-11 w-full grid-cols-3">
      <TabsTrigger value="account">Account</TabsTrigger>
      <TabsTrigger value="guest-passes">Guest passes</TabsTrigger>
      <TabsTrigger value="notifications">Notifications</TabsTrigger>
    </TabsList>
    <TabsContent value="account" className="space-y-3">
      {propertyStatus}
      <AccountSettings phone={phone} properties={properties.data ?? []} />
    </TabsContent>
    <TabsContent value="guest-passes" className="space-y-3">
      {propertyStatus}
      <GuestPasses properties={properties.data ?? []} />
    </TabsContent>
    <TabsContent value="notifications">
      <Notifications />
    </TabsContent>
  </Tabs>
}

export default function IntelparkAccount() {
  const account = useQuery({ queryKey: accountKey, queryFn: () => intelpark('account'), retry: false })
  if (account.error) return <QueryError error={account.error} retry={() => void account.refetch()} />
  if (!account.data) return <p role="status" className="text-sm">Loading Intelpark…</p>
  return account.data.phone ? <SignedIn key={account.data.phone} phone={account.data.phone} /> : <IntelparkSignIn />
}
