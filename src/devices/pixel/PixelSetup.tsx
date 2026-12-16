import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { invoke } from '@tauri-apps/api/core'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import type { Device } from '../types'

export default function PixelSetup({ onSaved, onCancel }: { onSaved: (device: Device) => void; onCancel: () => void }) {
  const [name, setName] = useState('Pixel Call Server')
  const [code, setCode] = useState('')
  const [address, setAddress] = useState('')
  const add = useMutation({
    mutationFn: () => invoke<Device>('add_pixel', { name, code, address: address.trim() || null }),
    onSuccess: onSaved,
  })

  return <form className="space-y-4" onSubmit={event => { event.preventDefault(); add.mutate() }}>
    <Button type="button" variant="ghost" size="sm" onClick={onCancel}>← Add device</Button>
    <Card className="gap-0 space-y-4 p-5">
      <Label className="grid gap-2">Name<Input required maxLength={80} value={name} onChange={event => setName(event.target.value)} /></Label>
      <Label className="grid gap-2">Frog connection code
        <Input required type="password" autoComplete="off" spellCheck={false} value={code}
          onChange={event => setCode(event.target.value)} placeholder="Paste the code from Pixel setup" />
      </Label>
      <Label className="grid gap-2">Current Pixel IP address (optional)
        <Input autoComplete="off" placeholder="Use the address in the code" value={address} onChange={event => setAddress(event.target.value)} />
      </Label>
      {add.error && <p role="alert" className="text-sm text-destructive">{String(add.error)}</p>}
      <Button disabled={!name.trim() || !code.trim() || add.isPending}>{add.isPending ? 'Connecting…' : 'Add Pixel'}</Button>
    </Card>
  </form>
}
