import { Ban, CircleCheck, CircleMinus, CirclePause, CircleX, Clock, LoaderCircle, TriangleAlert } from '@lucide/vue'
import type { Component } from 'vue'

/** Badge classes, icon and text colour per run/node status. */
export const STATUS: Record<string, { badge: string; icon: Component; color: string; spin?: boolean }> = {
  queued: { badge: 'bg-muted text-muted-foreground', icon: Clock, color: 'text-muted-foreground' },
  running: { badge: 'bg-info/15 text-info', icon: LoaderCircle, color: 'text-info', spin: true },
  waiting: { badge: 'bg-warning/20 text-foreground', icon: CirclePause, color: 'text-warning' },
  succeeded: { badge: 'bg-success/15 text-success', icon: CircleCheck, color: 'text-success' },
  succeeded_with_errors: { badge: 'bg-warning/20 text-foreground', icon: TriangleAlert, color: 'text-warning' },
  failed: { badge: 'bg-destructive/15 text-destructive', icon: CircleX, color: 'text-destructive' },
  skipped: { badge: 'bg-muted text-muted-foreground', icon: CircleMinus, color: 'text-muted-foreground' },
  cancelled: { badge: 'bg-muted text-muted-foreground', icon: Ban, color: 'text-muted-foreground' },
}

export function statusStyle(status: string) {
  return STATUS[status] ?? STATUS.queued
}
