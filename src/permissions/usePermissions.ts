import { onUnmounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { workspaceError } from '../workspace'
import { needsPermissionGuide, type PermissionAction, type PermissionReport } from './permissions'

export const PERMISSION_REFRESH_INTERVAL_MS = 5_000

export function usePermissions() {
  const report = ref<PermissionReport | null>(null)
  const checking = ref(false)
  const opening = ref(false)
  const error = ref('')
  const actionError = ref('')
  const guidance = ref('')
  const guideOpen = ref(false)
  const lastCheckedAt = ref<number | null>(null)
  const monitoring = ref(false)
  let timer: ReturnType<typeof setTimeout> | undefined
  let disposed = false
  let startupPending = true
  let refreshPending = false
  let revision = 0

  function clearTimer() {
    clearTimeout(timer)
    timer = undefined
  }

  function scheduleRefresh() {
    clearTimer()
    if (disposed || !monitoring.value || document.hidden) return
    timer = setTimeout(() => { void refresh() }, PERMISSION_REFRESH_INTERVAL_MS)
  }

  async function refresh() {
    if (disposed) return
    const requestRevision = ++revision
    if (checking.value) {
      refreshPending = true
      return
    }
    refreshPending = false
    clearTimer()
    checking.value = true
    error.value = ''
    try {
      const result = await invoke<PermissionReport>('inspect_permissions')
      if (disposed || requestRevision !== revision) return
      report.value = result
      lastCheckedAt.value = Date.now()
      if (startupPending) guideOpen.value = needsPermissionGuide(result)
    } catch (cause) {
      if (disposed || requestRevision !== revision) return
      report.value = null
      error.value = workspaceError(cause)
      if (startupPending) guideOpen.value = true
    } finally {
      if (!disposed) {
        checking.value = false
        if (requestRevision === revision) startupPending = false
        // Keep one trailing inspection; superseded results never reach the UI.
        if (refreshPending) void refresh()
        else scheduleRefresh()
      }
    }
  }

  function onVisibilityChange() {
    clearTimer()
    if (monitoring.value && !document.hidden) void refresh()
  }

  function startMonitoring() {
    if (disposed || monitoring.value) return
    monitoring.value = true
    document.addEventListener('visibilitychange', onVisibilityChange)
    if (!document.hidden) void refresh()
  }

  function stopMonitoring() {
    refreshPending = false
    revision += 1
    monitoring.value = false
    clearTimer()
    document.removeEventListener('visibilitychange', onVisibilityChange)
  }

  async function openSettings(action: PermissionAction) {
    if (opening.value) return
    opening.value = true
    actionError.value = ''
    guidance.value = ''
    try {
      await invoke('open_permission_settings', { action })
      guidance.value = '请在系统设置中确认实际执行程序的授权，返回 yoro 后会重新检测。打开设置不代表已完成授权；系统要求时请退出并重新打开 yoro。'
    } catch (cause) { actionError.value = workspaceError(cause) }
    finally { opening.value = false }
  }

  onUnmounted(() => {
    disposed = true
    stopMonitoring()
  })
  return {
    report, checking, opening, error, actionError, guidance, guideOpen,
    lastCheckedAt, monitoring, refresh, openSettings, startMonitoring, stopMonitoring,
  }
}
