import { Button } from '@/components/ui/button'
import { useMutation } from '@tanstack/react-query'
import GateIcon from './GateIcon'
import { toast } from 'sonner'
import type { Device } from '../types'
import { intelpark, message } from './intelpark'

export default function GateOpenButton({ gate, disabled, className, compact = false }: {
  gate: Device; disabled?: boolean; className?: string; compact?: boolean
}) {
  const open = useMutation({
    mutationFn: () => intelpark('open_gate', { deviceId: gate.id }),
    networkMode: 'always',
    onSuccess: () => toast.success('Intelpark accepted the open command'),
    onError: error => toast.error(message(error)),
  })
  return <Button size={compact ? 'sm' : 'lg'} className={className} disabled={disabled || open.isPending}
    onClick={() => open.mutate()}>
    <GateIcon aria-hidden="true" />
    <span className="max-w-full truncate">{open.isPending ? 'Sending…' : 'Open gate'}</span>
  </Button>
}
