<script setup lang="ts">
import { componentNames, installMethodNames, type ComponentName, type InstallJob, type InstallMethod, type ToolState } from './components'

const props = withDefaults(defineProps<{ tools: ToolState[]; checking: boolean; launching: boolean; job: InstallJob | null; error: string; titleId?: string }>(), { titleId: 'components-title' })
const statusText = { ready: '可用', missing: '未安装 · missing', broken: '已安装但未就绪', blocked: '缺少前置工具' }

// The Tauri command rejects a detached Tauri command object, so emit only a serializable string.
const emit = defineEmits<{ install: [component: ComponentName, method: InstallMethod]; refresh: [] }>()
function emitInstall(tool: ToolState, method: InstallMethod = 'official') {
  const component = tool.installOptions.length > 1 ? tool.name : (tool.prerequisite ?? tool.name)
  emit('install', component as ComponentName, tool.installOptions.length > 1 ? method : 'official')
}
function jobLabel(tool: ToolState, optionMethod?: InstallMethod) {
  if (props.job?.component !== tool.name || (optionMethod && props.job?.method !== optionMethod)) return
  return props.job.status === 'running' ? (tool.status === 'ready' ? '正在配置终端…' : '安装处理中…')
    : props.job.status === 'waiting' ? '重新打开安装窗口'
      : props.job.status === 'failed' ? (tool.status === 'ready' ? '重试终端配置' : '重试安装') : undefined
}
</script>

<template>
  <section class="card components-panel" :aria-labelledby="titleId">
    <div class="section-heading">
      <div><h2 :id="titleId">基础组件</h2><p>检查组件能否运行，按需安装到当前系统。</p></div>
      <button type="button" class="text-button" :disabled="checking || launching" @click="$emit('refresh')">{{ checking ? '正在检测…' : '刷新组件状态' }}</button>
    </div>
    <p v-if="!tools.length" class="field-help" role="status">{{ checking ? '正在检测已安装的组件…' : '尚未获取组件状态。' }}</p>
    <ul class="component-list">
      <li v-for="tool in tools" :key="tool.name" class="component-row" :data-component="tool.name">
        <div class="component-heading">
          <strong>{{ tool.displayName || componentNames[tool.name] }}</strong>
          <div class="component-actions">
            <span :class="tool.status">{{ tool.status === 'ready' && !tool.terminalReady ? '已安装 · 终端未配置' : statusText[tool.status] }}</span>
            <button v-if="tool.status === 'ready' && !tool.terminalReady && tool.installSupported" type="button" class="secondary-button"
              :aria-label="`配置终端 PATH：${tool.displayName || componentNames[tool.name]}`"
              :disabled="launching || job?.status === 'running'" @click="emitInstall(tool)">
              {{ jobLabel(tool) ?? '配置终端 PATH' }}
            </button>
            <template v-else-if="tool.status !== 'ready' && tool.installSupported && tool.installOptions.length > 1">
              <button v-for="option in tool.installOptions" :key="option.method" type="button" class="secondary-button"
                :aria-label="`${option.label}：${tool.displayName || componentNames[tool.name]}`" :title="option.hint"
                :disabled="launching || job?.status === 'running'" @click="emitInstall(tool, option.method)">
                {{ jobLabel(tool, option.method) ?? option.label }}
              </button>
            </template>
            <button v-else-if="tool.status !== 'ready' && tool.installSupported" type="button" class="secondary-button"
              :aria-label="`${tool.installLabel}：${tool.displayName || componentNames[tool.name]}`" :title="tool.installHint"
              :disabled="launching || job?.status === 'running'" @click="emitInstall(tool)">
              {{ jobLabel(tool) ?? tool.installLabel }}
            </button>
          </div>
        </div>
        <template v-if="tool.status === 'ready'">
          <p class="field-help">{{ tool.version }}</p>
          <p class="path component-path">{{ tool.executable }}</p>
          <p v-if="tool.terminalIssue" class="field-help">{{ tool.terminalIssue }}</p>
        </template>
        <template v-else>
          <p v-if="tool.issue" class="field-help">{{ tool.issue }}</p>
          <p v-for="hint in tool.prerequisiteHints ?? []" :key="hint" class="field-help">{{ hint }}</p>
          <p class="field-help">{{ tool.installSupported ? tool.installHint : '此系统暂不支持一键安装，请按组件官网说明安装。' }}</p>
          <div v-if="tool.installOptions.length > 1" class="install-options-help">
            <p v-for="option in tool.installOptions" :key="option.method" class="component-source">
              {{ installMethodNames[option.method] }}：{{ option.installMethod }} <span class="path">{{ option.docsUrl }}</span>
            </p>
          </div>
          <p v-else class="component-source">安装来源：{{ tool.installMethod }} <span class="path">{{ tool.docsUrl }}</span></p>
        </template>
      </li>
    </ul>
    <div v-if="job" class="install-result" :class="job.status" role="status" aria-live="polite">
      <strong>{{ componentNames[job.component] }} · {{ installMethodNames[job.method] }} · {{ { running: '正在安装', waiting: '等待系统安装', succeeded: '已确认可用', failed: '安装失败' }[job.status] }}</strong>
      <p>{{ job.message }}</p>
      <p v-if="job.status === 'waiting'" class="field-help">请在 Apple 系统窗口中完成安装；若已取消，可点击“重新打开安装窗口”。其他无依赖的组件可继续安装。</p>
      <details v-if="job.logPath"><summary>查看安装日志</summary><p class="path">{{ job.logPath }}</p><pre>{{ job.logTail || '等待安装程序输出…' }}</pre></details>
    </div>
    <p v-if="error" class="error" role="alert">{{ error }}</p>
  </section>
</template>
