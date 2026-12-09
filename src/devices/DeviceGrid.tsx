import { DndContext, DragOverlay, KeyboardSensor, PointerSensor, closestCenter, useSensor, useSensors } from '@dnd-kit/core'
import { SortableContext, rectSortingStrategy, sortableKeyboardCoordinates, useSortable } from '@dnd-kit/sortable'
import { CSS } from '@dnd-kit/utilities'
import { GripVertical, Lightbulb, Plus, Tv2 } from 'lucide-react'
import GateIcon from './gate/GateIcon'
import { useState } from 'react'
import { createPortal } from 'react-dom'
import { Button } from '@/components/ui/button'
import type { Device } from './types'

const cardClass = 'h-full min-h-32 w-full min-w-0 flex-col items-start justify-between rounded-xl bg-card p-4 text-left'

function DeviceCardContent({ device }: { device: Device }) {
  const Icon = device.type === 'tv' ? Tv2 : device.type === 'gate' ? GateIcon : Lightbulb
  return <>
      <span className="flex size-10 items-center justify-center rounded-lg bg-secondary"><Icon /></span>
      <span className="w-full min-w-0">
        <span className="block truncate font-semibold">{device.name}</span>
        <span className="font-mono block truncate text-[11px] text-muted-foreground">{device.address}</span>
      </span>
  </>
}

function DeviceCard({ device, onOpen, showHandle, sorting }: {
  device: Device; onOpen: () => void; showHandle: boolean; sorting: boolean
}) {
  const { attributes, listeners, setNodeRef, setActivatorNodeRef, transform, transition, isDragging } =
    useSortable({ id: device.id, disabled: !showHandle || sorting })
  return <div ref={setNodeRef} className={isDragging ? 'relative opacity-0' : 'relative'}
    style={{ transform: CSS.Transform.toString(transform), transition }}>
    <Button variant="outline" className={cardClass} onClick={onOpen}>
      <DeviceCardContent device={device} />
    </Button>
    {showHandle && <Button variant="ghost" size="icon-lg" ref={setActivatorNodeRef}
      className="absolute right-2 top-2 touch-none cursor-grab text-muted-foreground active:cursor-grabbing"
      {...attributes} {...listeners} aria-label={`Reorder ${device.name}`} title={`Drag to reorder ${device.name}`}>
      <GripVertical />
    </Button>}
  </div>
}

export default function DeviceGrid({ devices, onOpen, onAdd, onReorder, sorting }: {
  devices: Device[]; onOpen: (id: string) => void; onAdd: () => void
  onReorder: (deviceId: string, targetId: string) => void; sorting: boolean
}) {
  const sensors = useSensors(useSensor(PointerSensor, { activationConstraint: { distance: 6 } }),
    useSensor(KeyboardSensor, { coordinateGetter: sortableKeyboardCoordinates }))
  const [activeId, setActiveId] = useState<string | null>(null)
  const dragged = devices.find(device => device.id === activeId)
  const name = (id: string | number) => devices.find(device => device.id === id)?.name ?? 'Device'

  return <DndContext id="device-order" sensors={sensors} collisionDetection={closestCenter}
    accessibility={{
      announcements: {
        onDragStart: ({ active }) => `Picked up ${name(active.id)}.`,
        onDragOver: ({ over }) => over ? `Over ${name(over.id)}.` : undefined,
        onDragEnd: ({ active, over }) => over && active.id !== over.id ? `Moved ${name(active.id)}.` : 'Order unchanged.',
        onDragCancel: () => 'Reordering cancelled.',
      },
    }}
    onDragStart={({ active }) => setActiveId(String(active.id))}
    onDragCancel={() => setActiveId(null)}
    onDragEnd={({ active, over }) => {
      if (!sorting && over && active.id !== over.id) onReorder(String(active.id), String(over.id))
      setActiveId(null)
    }}>
    <div className="grid grid-cols-2 gap-3">
      <SortableContext items={devices.map(device => device.id)} strategy={rectSortingStrategy}>
        {devices.map(device => <DeviceCard key={device.id} device={device} showHandle={devices.length > 1} sorting={sorting}
          onOpen={() => onOpen(device.id)} />)}
      </SortableContext>
      <Button variant="outline" className="h-auto min-h-32 flex-col rounded-xl border-dashed bg-card"
        onClick={onAdd}><Plus size={24} /> Add device</Button>
    </div>
    {createPortal(<DragOverlay className="pointer-events-none">
      {dragged && <Button asChild variant="outline" className={cardClass}>
        <div aria-hidden="true">
          <DeviceCardContent device={dragged} />
          <span className="absolute right-2 top-2 grid size-10 place-items-center text-muted-foreground"><GripVertical /></span>
        </div>
      </Button>}
    </DragOverlay>, document.body)}
  </DndContext>
}
