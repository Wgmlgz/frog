import ConfirmAction from '@/components/ConfirmAction'
import { Button } from '@/components/ui/button'
import { Trash2 } from 'lucide-react'

export default function RemoveDeviceButton({ title = 'Remove device?', description, disabled, onRemove }: {
  title?: string; description: string; disabled: boolean; onRemove: () => void
}) {
  return <ConfirmAction title={title} description={description} label="Remove device" destructive onConfirm={onRemove}>
    <Button variant="outline" className="text-destructive" disabled={disabled}>
      <Trash2 aria-hidden="true" /> Remove device
    </Button>
  </ConfirmAction>
}
