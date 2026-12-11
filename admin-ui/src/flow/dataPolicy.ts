import { DataPolicy } from '@/gen/rustmation/v1/flow_pb'

export const dataPolicies = [
  { policy: DataPolicy.UNSPECIFIED, label: 'Use tenant default', detail: 'Follow the policy configured for this tenant.' },
  { policy: DataPolicy.FULL, label: 'Keep all data', detail: 'Keep node data from successful and unsuccessful runs.' },
  { policy: DataPolicy.ON_ERROR, label: 'Keep data on error', detail: 'Discard node data after a successful run. Keep it for failed or cancelled runs.' },
  { policy: DataPolicy.NONE, label: 'Discard after every run', detail: 'Keep status and item counts. Discard node data when the run finishes.' },
]

export function dataPolicyLabel(policy: DataPolicy): string | undefined {
  return dataPolicies.find((item) => item.policy === policy)?.label
}
