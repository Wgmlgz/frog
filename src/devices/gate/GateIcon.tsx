import type { ComponentProps } from 'react'

export default function GateIcon({ size = 24, ...props }: ComponentProps<'svg'> & { size?: number }) {
  return <svg viewBox="0 0 24 24" width={size} height={size} fill="none" stroke="currentColor"
    strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" {...props}>
    <path d="M4 8V7a1 1 0 0 1 1-1h3a1 1 0 0 1 1 1v1m0 5v6a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1v-6" />
    <rect x="3" y="8" width="18" height="5" rx="1" />
    <path d="m10 13 3-5m2 5 3-5" />
  </svg>
}
