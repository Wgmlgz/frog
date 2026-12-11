import { Slider } from '@/components/ui/slider'
import { cn } from '@/lib/utils'
import type { ComponentProps } from 'react'

const gradients = {
  brightness: '[&_[data-slot=slider-track]]:bg-[linear-gradient(90deg,#343b47,#858b94,#fff8e8)]',
  temperature: '[&_[data-slot=slider-track]]:bg-[linear-gradient(90deg,#ff9b43,#fff1da,#a8d1ff)]',
}

export default function LampSlider({ tone, className, ...props }: ComponentProps<typeof Slider> & {
  tone: keyof typeof gradients
}) {
  return <Slider {...props} className={cn(
    gradients[tone], '[&_[data-slot=slider-range]]:bg-transparent', className,
  )} />
}
