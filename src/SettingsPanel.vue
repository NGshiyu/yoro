<script setup lang="ts">
import { onMounted, onUnmounted, ref, type UnwrapNestedRefs } from 'vue'
import PermissionsPanel from './permissions/PermissionsPanel.vue'
import type { usePermissions } from './permissions/usePermissions'
import { invoke } from '@tauri-apps/api/core'
import { workspaceError } from './workspace'
import type { BuildInfo } from './build-info'

const props = defineProps<{ build: BuildInfo | null; buildError: string; permissions: UnwrapNestedRefs<ReturnType<typeof usePermissions>> }>()

const enabled = ref<boolean | null>(null)
const busy = ref(false)
const error = ref('')
const status = ref('')

async function refresh() {
  if (busy.value) return
  busy.value = true
  error.value = ''
  try {
    enabled.value = await invoke<boolean>('startup_enabled')
  } catch (cause) {
    enabled.value = null
    error.value = workspaceError(cause)
  } finally { busy.value = false }
}

async function toggle() {
  if (busy.value || enabled.value === null) return
  const requested = !enabled.value
  busy.value = true
  error.value = ''
  status.value = ''
  try {
    enabled.value = await invoke<boolean>('set_startup_enabled', { enabled: requested })
    if (enabled.value !== requested) throw new Error('系统未保存此设置，请重试。')
    status.value = enabled.value ? '已开启登录时启动。' : '已关闭登录时启动。'
  } catch (cause) {
    enabled.value = null
    error.value = workspaceError(cause)
  } finally { busy.value = false }
}

async function openSystemSettings() {
  error.value = ''
  try { await invoke('open_login_settings') }
  catch (cause) { error.value = workspaceError(cause) }
}

onMounted(() => {
  props.permissions.startMonitoring()
  void refresh()
  window.addEventListener('focus', refresh)
})
onUnmounted(() => {
  props.permissions.stopMonitoring()
  window.removeEventListener('focus', refresh)
})
</script>

<template>
  <header><div><p class="eyebrow">偏好设置</p><h1>设置</h1><p>持续查看授权状态，管理 yoro 的启动方式。</p></div></header>
  <div class="card"><PermissionsPanel :state="permissions" show-monitor /></div>
  <section class="card" aria-labelledby="build-title">
    <h2 id="build-title">版本与测试构建</h2>
    <dl v-if="build" class="directory-pair build-details">
      <div><dt>应用版本</dt><dd>v{{ build.version }}</dd></div>
      <div><dt>构建编号</dt><dd>{{ build.buildId }}</dd></div>
      <div><dt>构建时间（UTC）</dt><dd>{{ build.builtAt }}</dd></div>
      <div><dt>源码 SHA-256</dt><dd>{{ build.sourceSha256 }}</dd></div>
      <div><dt>Git 提交</dt><dd>{{ build.gitRevision }}</dd></div>
    </dl>
    <p v-else role="status">{{ buildError || '正在读取版本…' }}</p>
    <p class="field-help">反馈测试结果时请附上应用版本与构建编号。dev-unversioned 表示未编号的开发构建，不能作为测试发布版本。</p>
  </section>
  <section class="card" aria-labelledby="startup-title" :aria-busy="busy">
    <h2 id="startup-title">启动项</h2>
    <div class="setting-row">
      <div><h3 id="startup-label">登录时启动 yoro</h3><p id="startup-help" class="field-help">登录当前系统账户后自动打开 yoro。</p></div>
      <button type="button" class="startup-switch" role="switch" :aria-checked="enabled === true"
        aria-labelledby="startup-label" aria-describedby="startup-help"
        :disabled="busy || enabled === null" @click="toggle">
        {{ busy ? '读取或保存中…' : enabled === null ? '状态未知' : enabled ? '已开启' : '已关闭' }}
      </button>
    </div>
    <p class="field-help">开启后，yoro 会向系统登记登录启动项。具体状态可在“系统设置 → 通用 → 登录项”中查看；若系统拒绝登记，此处会显示错误。自动启动不会执行工作区配置。</p>
    <button type="button" class="text-button" @click="openSystemSettings">打开系统登录项设置</button>
    <p v-if="status" class="note" role="status">{{ status }}</p>
    <p v-if="error" class="error" role="alert">{{ error }} <button type="button" class="text-button" :disabled="busy" @click="refresh">重新读取</button></p>
  </section>
</template>
