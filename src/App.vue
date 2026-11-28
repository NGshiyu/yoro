<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, reactive, ref, watch } from 'vue'
import PermissionGuide from './permissions/PermissionGuide.vue'
import { usePermissions } from './permissions/usePermissions'
import { invoke } from '@tauri-apps/api/core'
import WorkspaceSetup from './WorkspaceSetup.vue'
import SettingsPanel from './SettingsPanel.vue'
import RepositorySettings from './RepositorySettings.vue'
import ComponentsPanel from './ComponentsPanel.vue'
import HomebrewPanel from './HomebrewPanel.vue'
import MisePanel from './MisePanel.vue'
import type { BuildInfo } from './build-info'
import { jobActive, type ComponentName, type InstallJob, type InstallMethod, type ToolState } from './components'
import { configStatus, riskLabel } from './copy'
import { workspaceError, type ActiveWorkspace, type WorkspaceContext } from './workspace'

type Directive = { id: string; kind: string; count: number; risk: string }
type Config = { scope: string; path: string; status: string; directives: Directive[]; issue?: string }
type Platform = { os: string; architecture: string; support: string }
type Inspection = { platform: Platform; tools: ToolState[]; configs: Config[] }
type Plan = { planId: string; executable: boolean; steps: { id: string; directive: string; risk: string; disposition: string }[]; warnings: string[] }
type Response<T> = { status: string; data: T }

const permissions = reactive(usePermissions())
const page = ref<'workspace' | 'components' | 'homebrew' | 'mise' | 'settings'>('components')
const build = ref<BuildInfo | null>(null)
const buildError = ref('')
const platform = ref<Platform | null>(null)
const platformError = ref('')
const content = ref<HTMLElement | null>(null)
const context = ref<WorkspaceContext | null>(null)
const activeWorkspace = ref<ActiveWorkspace | null>(null)
const setupOpen = ref(false)
const starting = ref(true)
const inspection = ref<Inspection | null>(null)
const plan = ref<Plan | null>(null)
const busy = ref(false)
const error = ref('')
const tools = ref<ToolState[]>([])
const toolsChecking = ref(false)
const installing = ref(false)
const installJob = ref<InstallJob | null>(null)
const componentError = ref('')
const gitResult = ref<{ ahead: number; behind: number; dirty: number } | null>(null)
const gitError = ref<{ code: string; message: string } | null>(null)
const gitChecking = ref(false)
let gitRevision = 0
let pollTimer: ReturnType<typeof setTimeout> | undefined
let disposed = false
const syncStatus = computed(() => {
  const git = tools.value.find(tool => tool.name === 'git')
  if (!git) return { kind: 'checking', label: componentError.value ? 'Git 检测失败' : '正在检测 Git…', detail: componentError.value }
  if (git.status !== 'ready') return { kind: 'git-missing', label: git.status === 'blocked' ? 'Git 需要命令行工具' : git.status === 'missing' ? 'Git 未安装' : 'Git 无法运行', detail: git.issue || '可在基础组件中安装 Git。' }
  if (!activeWorkspace.value?.repositoryUrl) return { kind: 'no-repo', label: 'Git 远程仓库未配置', detail: 'Git 已可运行。请在工作区中填写共享配置的远程仓库 URL。' }
  if (gitChecking.value) return { kind: 'checking', label: '正在检查远程提交…', detail: '正在获取远程提交；不会修改工作区文件。' }
  if (gitError.value) {
    const labels: Record<string, string> = {
      REPOSITORY_MISSING: '本地 Git 仓库未初始化', REMOTE_MISSING: 'Git 远程仓库未配置',
      REMOTE_MISMATCH: 'Git 远程地址不一致', NO_COMMITS: '本地 Git 仓库尚无提交',
      UPSTREAM_MISSING: 'Git 远程分支未配置', DETACHED_HEAD: 'Git 当前未处于分支',
      GIT_MISSING: 'Git 未安装', GIT_BROKEN: 'Git 无法运行',
      GIT_DEPENDENCY_MISSING: 'Git 需要命令行工具',
    }
    return { kind: 'error', label: labels[gitError.value.code] || 'Git 远程检查失败', detail: gitError.value.message }
  }
  if (!gitResult.value) return { kind: 'checking', label: 'Git 远程状态待检查', detail: '点击工作区的“检查配置”获取最新状态。' }
  const { ahead, behind, dirty } = gitResult.value
  const changes = [behind ? `落后 ${behind} 个提交` : '', ahead ? `${ahead} 个提交未推送` : '', dirty ? `${dirty} 项更改未提交` : ''].filter(Boolean)
  return changes.length ? { kind: 'behind', label: changes.join(' · '), detail: changes.join('；') } : { kind: 'synced', label: '已同步', detail: '本地与远程分支提交一致，且共享配置目录没有未提交更改。' }
})

async function refreshGit() {
  const revision = ++gitRevision
  gitResult.value = null
  gitError.value = null
  gitChecking.value = false
  const workspace = activeWorkspace.value
  if (tools.value.find(tool => tool.name === 'git')?.status !== 'ready' || !workspace?.repositoryUrl) return
  gitChecking.value = true
  try {
    const result = await invoke<{ ahead: number; behind: number; dirty: number }>('check_git_status', { path: workspace.remotePath, repositoryUrl: workspace.repositoryUrl })
    if (revision === gitRevision) gitResult.value = result
  } catch (cause) {
    if (revision === gitRevision) gitError.value = { code: typeof cause === 'object' && cause !== null && 'code' in cause ? String(cause.code) : 'CHECK_FAILED', message: workspaceError(cause) }
  } finally { if (revision === gitRevision) gitChecking.value = false }
}

async function refreshComponents() {
  if (toolsChecking.value) return
  toolsChecking.value = true
  componentError.value = ''
  try {
    tools.value = await invoke<ToolState[]>('inspect_components')
    void refreshGit()
  } catch (cause) { componentError.value = workspaceError(cause) }
  finally { toolsChecking.value = false }
}

async function loadPlatform() {
  platformError.value = ''
  try {
    platform.value = await invoke<Platform>('inspect_platform')
  } catch (cause) { platformError.value = workspaceError(cause) }
}

async function pollInstall() {
  if (disposed) return
  try {
    const previous = installJob.value
    const job = await invoke<InstallJob | null>('component_install_status')
    installJob.value = job
    if (job && (job.id !== previous?.id || job.status !== previous?.status) && !jobActive(job)) await refreshComponents()
  } catch (cause) { componentError.value = workspaceError(cause) }
  finally {
    if (!disposed) pollTimer = setTimeout(pollInstall, jobActive(installJob.value) ? 2000 : 10000)
  }
}

async function installComponent(component: ComponentName, method: InstallMethod) {
  if (installing.value || installJob.value?.status === 'running') return
  installing.value = true
  componentError.value = ''
  try {
    installJob.value = await invoke<InstallJob>('install_component', { component, method })
    if (!jobActive(installJob.value)) await refreshComponents()
  } catch (cause) { componentError.value = workspaceError(cause) }
  finally { installing.value = false }
}

const SIDEBAR_MIN = 190
const SIDEBAR_MAX = 420
const SIDEBAR_DEFAULT = 245
const SIDEBAR_KEY = 'yoro:sidebar-width'
const sidebarWidth = ref(SIDEBAR_DEFAULT)
const divider = ref<HTMLElement | null>(null)
const dragging = ref(false)
let dragStartX = 0
let dragStartWidth = 0

function clampWidth(width: number) {
  // Keep enough room for the content column on narrow windows.
  const max = Math.min(SIDEBAR_MAX, Math.max(SIDEBAR_MIN, window.innerWidth - 360))
  return Math.round(Math.min(Math.max(width, SIDEBAR_MIN), max))
}
function persistWidth() {
  localStorage.setItem(SIDEBAR_KEY, String(sidebarWidth.value))
}
function startDividerDrag(event: PointerEvent) {
  dragging.value = true
  dragStartX = event.clientX
  dragStartWidth = sidebarWidth.value
  divider.value?.setPointerCapture(event.pointerId)
}
function moveDividerDrag(event: PointerEvent) {
  if (!dragging.value) return
  sidebarWidth.value = clampWidth(dragStartWidth + event.clientX - dragStartX)
}
function endDividerDrag(event: PointerEvent) {
  if (!dragging.value) return
  dragging.value = false
  if (divider.value?.hasPointerCapture(event.pointerId)) divider.value.releasePointerCapture(event.pointerId)
  persistWidth()
}
function resetDividerWidth() {
  sidebarWidth.value = clampWidth(SIDEBAR_DEFAULT)
  persistWidth()
}
function onDividerKeydown(event: KeyboardEvent) {
  const step = event.key === 'ArrowLeft' ? -16 : event.key === 'ArrowRight' ? 16 : 0
  if (!step) return
  event.preventDefault()
  sidebarWidth.value = clampWidth(sidebarWidth.value + step)
  persistWidth()
}
function reclampWidth() {
  sidebarWidth.value = clampWidth(sidebarWidth.value)
}

async function scan() {
  if (!activeWorkspace.value) return
  busy.value = true
  error.value = ''
  plan.value = null
  try {
    const args = { remote: activeWorkspace.value.remotePath, local: activeWorkspace.value.localPath }
    inspection.value = (await invoke<Response<Inspection>>('inspect_workspace', args)).data
    tools.value = inspection.value.tools
    void refreshGit()
    plan.value = (await invoke<Response<Plan>>('preview_plan', args)).data
  } catch (cause) {
    inspection.value = null
    error.value = workspaceError(cause)
  } finally { busy.value = false }
}

async function selectWorkspace(workspace: ActiveWorkspace) {
  activeWorkspace.value = workspace
  if (context.value) {
    context.value.current = workspace
    context.value.issue = null
  }
  setupOpen.value = false
  page.value = 'workspace'
  await scan()
}

async function loadWorkspace() {
  starting.value = true
  error.value = ''
  try {
    context.value = await invoke<WorkspaceContext>('workspace_context')
    activeWorkspace.value = context.value.current
    setupOpen.value = !activeWorkspace.value
    if (activeWorkspace.value) await scan()
  } catch (cause) { error.value = workspaceError(cause) }
  finally {
    starting.value = false
    await nextTick()
    content.value?.scrollTo(0, 0)
  }
}

watch([setupOpen, page], async () => { await nextTick(); content.value?.scrollTo(0, 0) })
watch(() => activeWorkspace.value?.workspaceId, () => { void permissions.refresh() })
onMounted(() => {
  void invoke<BuildInfo>('build_info').then(value => { build.value = value })
    .catch(cause => { buildError.value = workspaceError(cause) })
  void loadPlatform()
  void refreshComponents()
  const stored = Number(localStorage.getItem(SIDEBAR_KEY))
  if (Number.isFinite(stored) && stored > 0) sidebarWidth.value = clampWidth(stored)
  window.addEventListener('resize', reclampWidth)
  window.addEventListener('focus', refreshComponents)
  window.addEventListener('focus', permissions.refresh)
  void permissions.refresh()
  void pollInstall()
})
onUnmounted(() => {
  disposed = true
  clearTimeout(pollTimer)
  window.removeEventListener('resize', reclampWidth)
  window.removeEventListener('focus', refreshComponents)
  window.removeEventListener('focus', permissions.refresh)
})
onMounted(loadWorkspace)
</script>

<template>
  <div class="app-shell" :class="{ dragging }" :style="{ '--sidebar-w': `${sidebarWidth}px` }">
    <aside class="sidebar" aria-label="主要导航">
      <div class="brand">yoro</div>
      <div class="build-label" aria-label="当前应用版本">
        <template v-if="build"><span>v{{ build.version }}</span><span>{{ build.buildId }}</span></template>
        <span v-else>{{ buildError ? '版本读取失败' : '读取版本…' }}</span>
      </div>
      <nav aria-label="功能菜单">
        <button type="button" class="nav-item" :aria-current="page === 'components' ? 'page' : undefined" @click="page = 'components'">
          <svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6"><path d="M12 3l8 4.5v9L12 21l-8-4.5v-9Z"/><path d="M12 12l8-4.5M12 12v9M12 12 4 7.5"/></svg>
          <span>基础组件</span>
        </button>
        <button type="button" class="nav-item" :aria-current="page === 'workspace' ? 'page' : undefined" @click="page = 'workspace'">
          <svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6"><path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z"/></svg>
          <span>工作区</span>
        </button>
        <button type="button" class="nav-item" :aria-current="page === 'homebrew' ? 'page' : undefined" @click="page = 'homebrew'">
          <svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6"><path d="M5 8h11v9a3 3 0 0 1-3 3H8a3 3 0 0 1-3-3V8Z"/><path d="M16 10h2a2 2 0 0 1 0 4h-2"/><path d="M8 4v2M12 4v2"/></svg>
          <span>Homebrew 管理</span>
        </button>
        <button type="button" class="nav-item" :aria-current="page === 'mise' ? 'page' : undefined" @click="page = 'mise'">
          <svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6"><path d="m12 3 9 4.5-9 4.5-9-4.5L12 3Z"/><path d="m3 12 9 4.5 9-4.5"/><path d="m3 16.5 9 4.5 9-4.5"/></svg>
          <span>mise 管理</span>
        </button>
        <span class="nav-item is-placeholder" aria-disabled="true">
          <svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6"><rect x="5" y="9" width="14" height="9" rx="2"/><path d="M12 9V6"/><circle cx="12" cy="4.5" r="1.5"/><path d="M9.5 13.5h.01M14.5 13.5h.01"/></svg>
          <span>Dotbot 引擎</span>
        </span>
        <span class="nav-item is-placeholder" aria-disabled="true">
          <svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6"><path d="M10.5 13.5a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1.2 1.2"/><path d="M13.5 10.5a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1.2-1.2"/></svg>
          <span>配置映射</span>
        </span>
        <span class="nav-item is-placeholder" aria-disabled="true">
          <svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6"><path d="M4 6.5l1.6 1.6L8.4 5"/><path d="M4 12.5l1.6 1.6L8.4 11"/><path d="M4 18.5l1.6 1.6L8.4 17"/><path d="M11.5 6.5H20M11.5 12.5H20M11.5 18.5H20"/></svg>
          <span>执行步骤</span>
        </span>
      </nav>
      <div class="sidebar-footer">
        <button type="button" class="nav-item" :aria-current="page === 'settings' ? 'page' : undefined" @click="page = 'settings'">
          <svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6"><path d="m9 3-1 3-3 1-2 5 2 5 3 1 1 3h6l1-3 3-1 2-5-2-5-3-1-1-3Z"/><circle cx="12" cy="12" r="3"/></svg>
          <span>设置</span>
        </button>
        <div class="sync-status" :class="syncStatus.kind" role="status" :title="syncStatus.detail">
          <span v-if="syncStatus.kind === 'git-missing'" class="status-warning" aria-hidden="true">⚠</span>
          <span v-else class="status-dot" aria-hidden="true"></span>
          <span>{{ syncStatus.label }}</span>
        </div>
      </div>
    </aside>
    <div
      ref="divider"
      class="sidebar-divider"
      role="separator"
      aria-orientation="vertical"
      aria-label="调整侧栏宽度"
      tabindex="0"
      :aria-valuenow="sidebarWidth"
      :aria-valuemin="SIDEBAR_MIN"
      :aria-valuemax="SIDEBAR_MAX"
      @pointerdown="startDividerDrag"
      @pointermove="moveDividerDrag"
      @pointerup="endDividerDrag"
      @pointercancel="endDividerDrag"
      @dblclick="resetDividerWidth"
      @keydown="onDividerKeydown"
    ></div>
    <main id="overview" ref="content">
      <SettingsPanel v-if="page === 'settings'" :build="build" :build-error="buildError" :permissions="permissions" />
      <HomebrewPanel v-if="page === 'homebrew'" :workspace="activeWorkspace" @open-workspace="page = 'workspace'" @open-components="page = 'components'" />
      <MisePanel v-if="page === 'mise'" :workspace="activeWorkspace" @open-workspace="page = 'workspace'" @open-components="page = 'components'" />
      <div v-if="page === 'components'">
        <header><div><p class="eyebrow">运行环境</p><h1>基础组件</h1><p>先检查平台和基础组件，再前往工作区配置目录与远程仓库。</p></div></header>
        <section class="card" aria-labelledby="platform-title">
          <h2 id="platform-title">平台</h2>
          <template v-if="platform">
            <strong>{{ platform.os }} · {{ platform.architecture }}</strong>
            <p>{{ platform.support === 'unverified' ? '当前版本尚未完成此平台的全部兼容性验证。' : '平台兼容性：' + platform.support }}</p>
          </template>
          <p v-else-if="platformError" class="error" role="alert">{{ platformError }} <button type="button" class="text-button" @click="loadPlatform">重新读取平台</button></p>
          <p v-else role="status">正在读取平台信息…</p>
        </section>
        <ComponentsPanel :tools="tools" :checking="toolsChecking" :launching="installing" :job="installJob" :error="componentError" @install="installComponent" @refresh="refreshComponents" />
        <button type="button" class="secondary-button" @click="page = 'workspace'">前往工作区</button>
      </div>
      <div v-show="page === 'workspace'">
      <header><div><p class="eyebrow">你的配置，你来选择</p><h1>{{ setupOpen || !activeWorkspace ? '设置工作区' : '工作区概览' }}</h1><p>{{ setupOpen || !activeWorkspace ? '选择存放位置，让 yoro 准备两个配置文件夹；也可以直接选用已有目录。' : '查看已选目录和配置状态，随时重新检查。' }}</p></div></header>
      <p v-if="starting" class="card" role="status">正在读取工作区…</p>
      <p v-if="context?.issue" class="note" role="status">{{ context.issue }}</p>
      <WorkspaceSetup v-if="context && setupOpen" :context="context" :can-cancel="Boolean(activeWorkspace)" @selected="selectWorkspace" @cancel="setupOpen = false" />
      <section v-if="activeWorkspace && !setupOpen" class="card" aria-labelledby="active-workspace-title">
        <div class="section-heading"><h2 id="active-workspace-title">当前工作区</h2><button type="button" class="text-button" :disabled="busy" @click="setupOpen = true">更换工作区</button></div>
        <dl class="directory-pair"><div><dt>共享配置</dt><dd>{{ activeWorkspace.remotePath }}</dd></div><div><dt>本机配置</dt><dd>{{ activeWorkspace.localPath }}</dd></div></dl>
        <p class="field-help">本机配置不会由 yoro 加入 Git 同步。私人云盘或 NAS 的传输由相应服务负责。</p>
        <button type="button" :disabled="busy" @click="scan">{{ busy ? '正在检查…' : '检查配置' }}</button>
      </section>
      <p v-if="error" class="error" role="alert">{{ error }} <button v-if="!context && !starting" class="text-button" type="button" @click="loadWorkspace">重试</button></p>
      <RepositorySettings v-if="activeWorkspace && !setupOpen" :key="activeWorkspace.workspaceId" :workspace="activeWorkspace" :home-path="context?.homePath ?? ''" @saved="selectWorkspace" />
      <template v-if="inspection && !setupOpen">
        <section v-for="config in inspection.configs" :key="config.scope" class="card"><h2>{{ config.scope === 'local' ? '本机配置' : '共享配置' }}</h2><p class="path">{{ config.path }}</p><p>状态：{{ configStatus(config.status) }} <span v-if="config.issue">· {{ config.issue }}</span></p><ul><li v-for="directive in config.directives" :key="directive.id"><span>{{ directive.kind }} · {{ directive.count }} 项</span><span>{{ riskLabel(directive.risk) }}</span></li></ul></section>
        <section v-if="plan" class="card"><h2>配置执行预览 <small>仅查看，尚未执行</small></h2><p>预览编号：<code>{{ plan.planId.slice(0, 16) }}</code></p><ul><li v-for="step in plan.steps" :key="step.id"><span>{{ step.id }}</span><span>{{ riskLabel(step.risk) }}</span></li></ul><p v-for="warning in plan.warnings" :key="warning" class="note">{{ warning }}</p></section>
      </template>
      </div>
    </main>
  </div>
  <PermissionGuide :state="permissions" @close="permissions.guideOpen = false" />
</template>
