<script setup lang="ts">
import { computed, type UnwrapNestedRefs } from 'vue'
import { PERMISSION_REFRESH_INTERVAL_MS, type usePermissions } from './usePermissions'
import { permissionStatusLabels } from './permissions'
import './permissions.css'

const props = defineProps<{
  state: UnwrapNestedRefs<ReturnType<typeof usePermissions>>
  idPrefix?: string
  showMonitor?: boolean
}>()
const refreshSeconds = PERMISSION_REFRESH_INTERVAL_MS / 1000
const lastChecked = computed(() => {
  if (props.state.lastCheckedAt === null) return null
  const date = new Date(props.state.lastCheckedAt)
  return { iso: date.toISOString(), label: date.toLocaleString('zh-CN', { hour12: false }) }
})
</script>

<template>
  <section class="permissions-panel" :aria-labelledby="`${idPrefix || 'settings'}-permissions-title`" :aria-busy="state.checking">
    <div class="section-heading">
      <div>
        <h2 :id="`${idPrefix || 'settings'}-permissions-title`">{{ showMonitor ? '授权状态监测' : '权限与访问' }}</h2>
        <p>{{ showMonitor ? '查看 yoro 当前所需的访问权限与授权状态。' : '检查当前能否访问配置目录，并说明安装软件时可能需要的授权。' }}</p>
      </div>
      <button type="button" class="text-button" :disabled="state.checking" @click="state.refresh">
        {{ state.checking ? '正在检测…' : '重新检测' }}
      </button>
    </div>
    <div v-if="showMonitor" class="permission-monitor" aria-label="授权监测状态">
      <p class="permission-monitor-state">{{ state.error ? '检测失败，等待重试' : state.monitoring ? '自动监测中' : '自动监测已暂停' }}</p>
      <p class="field-help">停留此页时，每次检测结束 {{ refreshSeconds }} 秒后自动复检；窗口隐藏时暂停，返回后立即刷新。</p>
      <p class="field-help">最近成功检测：<time v-if="lastChecked" :datetime="lastChecked.iso">{{ lastChecked.label }}</time><span v-else>尚未完成</span></p>
    </div>
    <p v-if="state.error" class="error" role="alert">权限检测失败：{{ state.error }}。{{ showMonitor ? '当前状态无法确认，将自动重试，也可点击重新检测。' : '可重新检测或稍后在设置中处理。' }}</p>
    <p v-if="!state.report && !state.error" class="field-help" role="status">正在检查权限，不会请求管理员密码…</p>
    <ul v-if="state.report" class="permission-list">
      <li v-for="item in state.report.items" :key="item.id" class="permission-row" :data-permission="item.id" :data-status="item.status">
        <div class="permission-copy">
          <div class="permission-heading">
            <h3>{{ item.title }}</h3>
            <span v-if="showMonitor" class="permission-requirement">{{ item.required ? '当前必需' : item.status === 'notRequired' ? '无需申请' : '按需使用' }}</span>
            <span class="permission-status" :class="item.status">
              <svg v-if="item.status === 'granted'" aria-hidden="true" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.8"><circle cx="10" cy="10" r="8"/><path d="m6 10 3 3 5-6"/></svg>
              <svg v-else-if="['denied', 'unknown', 'unavailable'].includes(item.status)" aria-hidden="true" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.8"><path d="m10 2 9 16H1Z M10 7v5 M10 14v1"/></svg>
              {{ permissionStatusLabels[item.status] }}
            </span>
          </div>
          <p class="field-help">{{ item.detail }}</p>
          <details v-if="item.id === 'administrator'" class="permission-instructions">
            <summary>如何完成管理员认证</summary>
            <p class="field-help">在基础组件或软件恢复页面选择需要执行的安装。出现系统认证窗口或终端密码提示时，在该窗口完成认证。yoro 不接收或保存密码，也不会在启动时自动提权。</p>
            <p v-if="state.report.os === 'linux'" class="field-help">在 Linux 基础组件页点击安装后，如需创建 Homebrew 标准目录，系统终端会提示 sudo 认证。完成认证后将自动继续安装，按 Ctrl+C 可取消。</p>
            <p class="field-help">sudo 认证有时效，并可能只对当前终端有效；在另一个终端执行 sudo 不代表 yoro 已获得管理员权限。</p>
          </details>
        </div>
        <button v-if="item.action" type="button" class="secondary-button" :disabled="state.opening"
          :aria-label="`打开${item.title}系统设置`" @click="state.openSettings(item.action)">
          {{ item.action === 'appManagement' ? '打开应用管理' : '打开完全磁盘访问' }}
        </button>
      </li>
    </ul>
    <p v-if="state.actionError" class="error" role="alert">{{ state.actionError }}</p>
    <p v-if="state.guidance" class="permission-guidance" role="status">{{ state.guidance }}</p>
    <p v-if="state.report?.os === 'macos'" class="field-help permission-footnote">“需在系统设置确认”不代表未授权。macOS 未提供这些权限的通用公开查询接口，请以系统设置和实际操作结果为准。</p>
  </section>
</template>
