import ConfirmAction from '@/components/ConfirmAction'
import { Button } from '@/components/ui/button'
import { useMutation } from '@tanstack/react-query'
import GateIcon from './GateIcon'
import { toast } from 'sonner'
import type { Device } from '../types'
import { intelpark, message } from './intelpark'

export default function GateOpenButton({ gate, disabled, className }: {
  gate: Device; disabled?: boolean; className?: string
}) {
  const open = useMutation({
    mutationFn: () => intelpark('open_gate', { deviceId: gate.id }),
    onSuccess: () => toast.success('Intelpark accepted the open command'),
    onError: error => toast.error(message(error)),
  })
  return <ConfirmAction title="Open gate?" label="Open gate"
    description={`Send an opening command to ${gate.name}${gate.address ? ` (${gate.address})` : ''}.`}
    onConfirm={() => open.mutate()}>
    <Button size="lg" className={className} disabled={disabled || open.isPending}>
      <GateIcon />{open.isPending ? 'Sending…' : 'Open gate'}
    </Button>
  </ConfirmAction>
}
