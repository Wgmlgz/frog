import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { NativeSelect, NativeSelectOption } from '@/components/ui/native-select'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { invoke } from '@tauri-apps/api/core'
import { useState } from 'react'
import { toast } from 'sonner'
import { xiaomiAccountsKey, xiaomiRegions, type XiaomiLoginStep } from './xiaomi'

export default function XiaomiSignIn({ step, onStep, disabled = false, forLamp = false }: {
  step: XiaomiLoginStep | null; onStep: (step: XiaomiLoginStep) => void; disabled?: boolean; forLamp?: boolean
}) {
  const cache = useQueryClient()
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const [region, setRegion] = useState('all')
  const [code, setCode] = useState('')
  const signIn = useMutation({
    mutationFn: () => {
      if (step?.status === 'captcha') return invoke<XiaomiLoginStep>('submit_xiaomi_captcha', { code })
      if (step?.status === 'email_code') return invoke<XiaomiLoginStep>('submit_xiaomi_email', { code })
      return invoke<XiaomiLoginStep>('begin_xiaomi_setup', { username, password, region })
    },
    onSuccess: next => {
      setPassword('')
      setCode('')
      onStep(next)
      if (next.status === 'ready') void cache.invalidateQueries({ queryKey: xiaomiAccountsKey })
    },
    onError: error => toast.error(error instanceof Error ? error.message : String(error)),
  })
  if (step?.status === 'ready') return null

  return <form className="space-y-3" onSubmit={event => {
    event.preventDefault()
    if (!disabled && !signIn.isPending) signIn.mutate()
  }}>
    {step === null ? <>
      <Label className="grid gap-2"><span className="text-sm">Xiaomi account</span>
        <Input autoComplete="username" placeholder="Email or phone" required value={username}
          onChange={event => setUsername(event.target.value)} />
      </Label>
      <Label className="grid gap-2"><span className="text-sm">Password</span>
        <Input type="password" autoComplete="current-password" required value={password}
          onChange={event => setPassword(event.target.value)} />
      </Label>
      <Label className="grid gap-2"><span className="text-sm">Xiaomi Home region</span>
        <NativeSelect value={region} onChange={event => setRegion(event.target.value)}>
          {Object.entries(xiaomiRegions).map(([id, name]) => <NativeSelectOption key={id} value={id}>{name}</NativeSelectOption>)}
        </NativeSelect>
      </Label>
    </> : step.status === 'captcha' ? <>
      <p className="text-sm">{step.wrong ? 'That CAPTCHA was rejected. Try the new image.' : 'Type the characters shown below.'}</p>
      <img className="max-w-full rounded-lg bg-white p-2" src={step.image} alt="Xiaomi sign-in CAPTCHA" />
      <Label className="grid gap-2"><span className="text-sm">CAPTCHA characters</span>
        <Input required value={code} onChange={event => setCode(event.target.value)} />
      </Label>
    </> : <>
      <p className="text-sm">Enter the verification code Xiaomi sent to your account email.</p>
      <Label className="grid gap-2"><span className="text-sm">Email code</span>
        <Input className="font-mono" inputMode="numeric" autoComplete="one-time-code" required value={code}
          onChange={event => setCode(event.target.value)} />
      </Label>
    </>}
    <Button size="lg" className="w-full" disabled={disabled || signIn.isPending || (step ? !code.trim() : !username.trim() || !password)}>
      {signIn.isPending ? (step ? 'Checking…' : 'Signing in…') :
        step?.status === 'captcha' ? 'Continue' : step?.status === 'email_code' ? 'Verify email code' :
          forLamp ? 'Retrieve token' : 'Sign in'}
    </Button>
  </form>
}
