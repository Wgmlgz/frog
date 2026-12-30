import { DndContext, DragOverlay, KeyboardSensor, PointerSensor, closestCenter, useSensor, useSensors } from '@dnd-kit/core'
import { SortableContext, rectSortingStrategy, sortableKeyboardCoordinates, useSortable } from '@dnd-kit/sortable'
import { CSS } from '@dnd-kit/utilities'
import { Wind, Coffee, GripVertical, WashingMachine, Lightbulb, Monitor, Bot, Plus, Smartphone, Tv2 } from 'lucide-react'
import GateIcon from './gate/GateIcon'
import { useState } from 'react'
import { createPortal } from 'react-dom'
import { Button } from '@/components/ui/button'
import { useDeviceStatuses, type DeviceStatus } from './device-status'
import type { Device } from './types'

const cardClass = 'relative h-16 w-full min-w-0 gap-1.5 rounded-xl bg-card px-2'
const handleClass = 'absolute right-1 top-1/2 -translate-y-1/2 text-muted-foreground'
const statusAppearance = {
  unknown: { label: 'Status unknown', className: 'bg-secondary' },
  offline: { label: 'Unavailable', className: 'bg-red-600 text-white' },
  connected: { label: 'Connected', className: 'bg-secondary' },
  idle: { label: 'Connected, idle or off', className: 'bg-secondary' },
  active: { label: 'Active', className: 'bg-black text-white dark:bg-white dark:text-black' },
} satisfies Record<DeviceStatus, { label: string; className: string }>

function DeviceCardContent({ device, status }: { device: Device; status: DeviceStatus }) {
  const Icon = device.type === 'tv' ? Tv2 : device.type === 'frog' ? Monitor : device.type === 'pixel' ? Smartphone : device.type === 'gate' ? GateIcon : device.type === 'polaris_kettle' ? Coffee : device.type === 'bosch_dishwasher' ? WashingMachine : device.type === 'robot_vacuum' ? Bot : device.type === 'openwrt' ? Monitor : device.type === 'qingping' ? Wind : Lightbulb
  const appearance = statusAppearance[status]
  return <>
      <span className={`grid size-8 shrink-0 place-items-center rounded-lg ${appearance.className}`}
        title={appearance.label} aria-hidden="true"><Icon /></span>
      <span className="min-w-0 flex-1 truncate text-center font-semibold desktop:text-start" title={device.name}>{device.name}</span>
  </>
}

function DeviceCard({ device, status, onOpen, showHandle, sorting }: {
  device: Device; status: DeviceStatus; onOpen: () => void; showHandle: boolean; sorting: boolean
}) {
  const { attributes, listeners, setNodeRef, setActivatorNodeRef, transform, transition, isDragging } =
    useSortable({ id: device.id, disabled: !showHandle || sorting })
  return <div ref={setNodeRef} className={isDragging ? 'relative opacity-0' : 'relative'}
    style={{ transform: CSS.Transform.toString(transform), transition }}>
    <Button variant="outline" className={`${cardClass}${showHandle ? ' pr-10' : ''}`} onClick={onOpen}
      aria-label={`${device.name}, ${statusAppearance[status].label}`}>
      <DeviceCardContent device={device} status={status} />
    </Button>
    {showHandle && <Button variant="ghost" size="icon-sm" ref={setActivatorNodeRef}
      className={`${handleClass} touch-none cursor-grab active:cursor-grabbing`}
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
  const statuses = useDeviceStatuses(devices)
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
    <div className="grid grid-cols-2 gap-3 desktop:grid-cols-[repeat(auto-fill,minmax(min(100%,13rem),1fr))] desktop:gap-3.5">
      <SortableContext items={devices.map(device => device.id)} strategy={rectSortingStrategy}>
        {devices.map(device => <DeviceCard key={device.id} device={device} status={statuses.get(device.id) ?? 'unknown'}
          showHandle={devices.length > 1} sorting={sorting} onOpen={() => onOpen(device.id)} />)}
      </SortableContext>
      <Button variant="outline" className="h-16 rounded-xl bg-card px-2"
        onClick={onAdd}><Plus /> Add device</Button>
    </div>
    {createPortal(<DragOverlay className="pointer-events-none">
      {dragged && <Button asChild variant="outline" className={`${cardClass} pr-10`}>
        <div aria-hidden="true">
          <DeviceCardContent device={dragged} status={statuses.get(dragged.id) ?? 'unknown'} />
          <span className={`${handleClass} grid size-8 place-items-center`}><GripVertical /></span>
        </div>
      </Button>}
    </DragOverlay>, document.body)}
  </DndContext>
}
