export type PermissionStatus = 'granted' | 'denied' | 'manualCheck' | 'onDemand' | 'notRequired' | 'unavailable' | 'unknown'
export type PermissionAction = 'appManagement' | 'fullDiskAccess'
export type PermissionItem = {
  id: string
  title: string
  status: PermissionStatus
  detail: string
  action: PermissionAction | null
  required: boolean
}
export type PermissionReport = { os: string; items: PermissionItem[] }

export const permissionStatusLabels: Record<PermissionStatus, string> = {
  granted: '检查通过',
  denied: '访问被拒绝',
  manualCheck: '需在系统设置确认',
  onDemand: '执行时认证',
  notRequired: '当前无需授权',
  unavailable: '不可用',
  unknown: '无法确认',
}

export function needsPermissionGuide(report: PermissionReport): boolean {
  return report.items.some(item => ['denied', 'manualCheck', 'unavailable', 'unknown'].includes(item.status))
}
