import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { NativeSelect, NativeSelectOption } from '@/components/ui/native-select'
import { Textarea } from '@/components/ui/textarea'
import { useMutation } from '@tanstack/react-query'
import { invoke } from '@tauri-apps/api/core'
import { useState } from 'react'
import { toast } from 'sonner'
import type { Device } from '../types'

export type ComputerOptions = {
  host: string
  port: number
  os: 'windows' | 'linux' | 'macos'
  transport: 'ssh' | 'frog'
  username: string
  fingerprint: string
  mac: string
  broadcast: string
}

const defaults: ComputerOptions = {
  host: '', port: 22, os: 'windows', transport: 'ssh', username: '', fingerprint: '', mac: '', broadcast: '255.255.255.255',
}

export default function ComputerSettings({ device, settings = defaults, disabled, onSaved, onCancel }: {
  device?: Device
  settings?: ComputerOptions
  disabled?: boolean
  onSaved: (updated: Device) => void
  onCancel: () => void
}) {
  const [name, setName] = useState(device?.name ?? '')
  const [options, setOptions] = useState(settings)
  const [credential, setCredential] = useState('')
  const viaFrog = options.transport === 'frog'
  const keepingCredential = device && settings.transport === options.transport
  const change = <K extends keyof ComputerOptions>(key: K, value: ComputerOptions[K]) => {
    setOptions(current => ({ ...current, [key]: value }))
  }
  const save = useMutation({
    mutationKey: ['save-computer', device?.id],
    mutationFn: () => invoke<Device>('save_computer', {
      deviceId: device?.id ?? null,
      name,
      options: { ...options, broadcast: options.mac.trim() ? options.broadcast.trim() : defaults.broadcast },
      credential,
    }),
    onSuccess: updated => {
      toast.success(device ? 'Computer settings saved' : 'Computer added')
      onSaved(updated)
    },
  })

  return <Card className="p-5">
    <form className="space-y-4" onSubmit={event => {
      event.preventDefault()
      if (!disabled && !save.isPending) save.mutate()
    }}>
      <h2 className="font-semibold">{device ? 'Connection settings' : 'Add a computer'}</h2>

      <div className="grid gap-3 sm:grid-cols-2">
        <Label className="grid gap-2">Name
          <Input required maxLength={80} value={name} onChange={event => setName(event.target.value)} />
        </Label>
        <Label className="grid gap-2">Operating system
          <NativeSelect className="w-full" value={options.os}
            onChange={event => change('os', event.target.value as ComputerOptions['os'])}>
            <NativeSelectOption value="windows">Windows</NativeSelectOption>
            <NativeSelectOption value="linux">Linux (systemd)</NativeSelectOption>
            <NativeSelectOption value="macos">macOS</NativeSelectOption>
          </NativeSelect>
        </Label>
        <Label className="grid gap-2">Connect using
          <NativeSelect className="w-full" value={options.transport} onChange={event => {
            const transport = event.target.value as ComputerOptions['transport']
            setOptions(current => ({ ...current, transport, port: transport === settings.transport ? settings.port : transport === 'frog' ? 47921 : 22 }))
            setCredential('')
          }}>
            <NativeSelectOption value="ssh">SSH</NativeSelectOption>
            <NativeSelectOption value="frog">Frog LAN API</NativeSelectOption>
          </NativeSelect>
        </Label>
        <Label className="grid gap-2">{viaFrog ? 'API port' : 'SSH port'}
          <Input type="number" required min={1} max={65535} value={options.port || ''}
            onChange={event => change('port', Number(event.target.value))} />
        </Label>
        <Label className="grid gap-2 sm:col-span-2">Hostname or IP address
          <Input required autoCapitalize="none" spellCheck={false} value={options.host} placeholder="192.168.1.50"
            onChange={event => change('host', event.target.value)} />
        </Label>
        {!viaFrog && <>
        <Label className="grid gap-2">SSH username
          <Input required autoCapitalize="none" spellCheck={false} value={options.username}
            onChange={event => change('username', event.target.value)} />
        </Label>
        <Label className="grid gap-2">Ed25519 host fingerprint
          <Input required autoCapitalize="none" spellCheck={false} value={options.fingerprint} placeholder="SHA256:…"
            onChange={event => change('fingerprint', event.target.value)} />
        </Label>
        </>}
      </div>
      {viaFrog ? <div className="space-y-2">
        <p className="text-sm text-muted-foreground">On the target computer, open Frog → Settings → LAN power API, enable it, and copy its token.</p>
        <Label className="grid gap-2">API token
          <Input type="password" required={!keepingCredential} autoComplete="off" spellCheck={false}
            value={credential} onChange={event => setCredential(event.target.value)}
            placeholder={keepingCredential ? 'Leave blank to keep the saved token' : undefined} />
        </Label>
      </div> : <>
      <p className="text-xs text-muted-foreground">On the computer, run <code>ssh-keygen -lf</code> on its <code>ssh_host_ed25519_key.pub</code> file and copy the <code>SHA256:…</code> value.</p>
      <Label className="grid gap-2">OpenSSH private key
        <Textarea required={!keepingCredential} autoComplete="off" autoCapitalize="none" spellCheck={false} rows={3}
          className="font-mono" value={credential} onChange={event => setCredential(event.target.value)}
          placeholder={keepingCredential ? 'Leave blank to keep the saved key' : 'Paste the dedicated key without a passphrase'} />
      </Label>
      </>}
      <div className="grid gap-3 border-t pt-4 sm:grid-cols-2">
        <Label className="grid gap-2">Wake-on-LAN MAC (optional)
          <Input value={options.mac} placeholder="00:11:22:33:44:55" autoCapitalize="none" spellCheck={false}
            onChange={event => change('mac', event.target.value)} />
        </Label>
        <Label className="grid gap-2">IPv4 broadcast address
          <Input required={!!options.mac.trim()} disabled={!options.mac.trim()} value={options.broadcast} spellCheck={false}
            onChange={event => change('broadcast', event.target.value)} />
        </Label>
      </div>
      <p className="text-xs text-muted-foreground">Use the wired adapter’s MAC. Wake depends on the computer and its power state.</p>
      {save.isError && <p role="alert" className="text-sm text-destructive">{String(save.error)}</p>}
      <div className="flex flex-wrap gap-2">
        <Button type="submit" disabled={disabled || save.isPending}>{save.isPending ? 'Saving…' : device ? 'Save settings' : 'Add computer'}</Button>
        <Button type="button" variant="outline" disabled={save.isPending} onClick={onCancel}>Cancel</Button>
      </div>
    </form>
  </Card>
}
