<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'
import { workspaceError, type ActiveWorkspace, type WorkspaceContext, type WorkspaceMode, type WorkspacePreview, type WorkspaceRequest } from './workspace'

const props = defineProps<{ context: WorkspaceContext; canCancel: boolean }>()
const emit = defineEmits<{ selected: [workspace: ActiveWorkspace]; cancel: [] }>()
const mode = ref<WorkspaceMode>(props.context.current ? 'existing' : 'create')
const parentPath = ref(props.context.defaultParentPath)
const remotePath = ref(props.context.current?.remotePath ?? '')
const localPath = ref(props.context.current?.localPath ?? '')
const repositoryUrl = ref(props.context.current?.repositoryUrl ?? '')
const preview = ref<WorkspacePreview | null>(null)
const error = ref('')
const errorCode = ref('')
const checking = ref(false)
const saving = ref(false)
const choosing = ref(false)
let revision = 0

const request = computed<WorkspaceRequest>(() => ({
  mode: mode.value,
  repositoryUrl: repositoryUrl.value.trim(),
  parentPath: mode.value === 'create' ? parentPath.value.trim() || null : null,
  remotePath: mode.value === 'existing' ? remotePath.value.trim() || null : null,
  localPath: mode.value === 'existing' ? localPath.value.trim() || null : null,
}))
const readyToCheck = computed(() => mode.value === 'create' || Boolean(remotePath.value.trim() && localPath.value.trim()))
const newFiles = computed(() => preview.value?.changes.filter(change => change.kind === 'create_file') ?? [])

async function refreshPreview() {
  const currentRevision = ++revision
  preview.value = null
  error.value = ''
  errorCode.value = ''
  if (!readyToCheck.value) { checking.value = false; return }
  checking.value = true
  try {
    const result = await invoke<WorkspacePreview>('preview_workspace_setup', { request: request.value })
    if (currentRevision === revision) preview.value = result
  } catch (cause) {
    if (currentRevision === revision) {
      error.value = workspaceError(cause)
      errorCode.value = typeof cause === 'object' && cause !== null && 'code' in cause ? String(cause.code) : ''
    }
  } finally {
    if (currentRevision === revision) checking.value = false
  }
}

async function chooseDirectory(field: 'parent' | 'remote' | 'local') {
  choosing.value = true
  try {
    const selection = await open({
      directory: true,
      multiple: false,
      title: field === 'parent' ? '选择工作区的存放位置' : field === 'remote' ? '选择共享配置目录' : '选择本机配置目录',
      defaultPath: field === 'parent' ? props.context.homePath : (field === 'remote' ? remotePath.value : localPath.value) || props.context.homePath,
    })
    if (typeof selection !== 'string') return
    if (field === 'parent') parentPath.value = selection
    else if (field === 'remote') remotePath.value = selection
    else localPath.value = selection
  } catch (cause) {
    error.value = workspaceError(cause)
  } finally { choosing.value = false }
}

async function useExistingDirectories() {
  if (saving.value || choosing.value || checking.value || mode.value !== 'create') return
  ++revision
  saving.value = true
  error.value = ''
  errorCode.value = ''
  try {
    const workspace = await invoke<ActiveWorkspace>('use_existing_workspace', {
      parentPath: parentPath.value.trim() || null,
      repositoryUrl: repositoryUrl.value.trim(),
    })
    emit('selected', workspace)
  } catch (cause) {
    error.value = workspaceError(cause)
    errorCode.value = typeof cause === 'object' && cause !== null && 'code' in cause ? String(cause.code) : ''
  } finally { saving.value = false }
}

async function saveWorkspace() {
  if (!preview.value || checking.value || saving.value) return
  saving.value = true
  error.value = ''
  try {
    const workspace = await invoke<ActiveWorkspace>('save_workspace_setup', { request: request.value, planId: preview.value.planId })
    emit('selected', workspace)
  } catch (cause) {
    error.value = workspaceError(cause)
    preview.value = null
  } finally { saving.value = false }
}

watch(request, refreshPreview)
onMounted(refreshPreview)
</script>

<template>
  <section class="card setup-card" aria-labelledby="workspace-title" :aria-busy="saving || checking">
    <div class="section-heading"><div><h2 id="workspace-title">选择配置的存放方式</h2><p>工作区由共享配置和本机配置两个目录组成。</p></div><button v-if="canCancel" type="button" class="text-button" :disabled="saving" @click="emit('cancel')">取消</button></div>
    <form @submit.prevent="saveWorkspace">
      <fieldset class="workspace-modes" :disabled="saving">
        <legend class="sr-only">工作区来源</legend>
        <label class="mode-option" :class="{ selected: mode === 'create' }">
          <input v-model="mode" type="radio" name="workspace-mode" value="create" />
          <span><strong>新建工作区</strong><small>选一个位置，由 yoro 创建两个配置文件夹</small></span>
        </label>
        <label class="mode-option" :class="{ selected: mode === 'existing' }">
          <input v-model="mode" type="radio" name="workspace-mode" value="existing" />
          <span><strong>使用已有目录</strong><small>选用你自己的文件夹，并保留原有配置</small></span>
        </label>
      </fieldset>

      <template v-if="mode === 'create'">
        <div class="path-field"><label for="parent-path">工作区存放位置</label><div class="path-control"><input id="parent-path" v-model="parentPath" :disabled="saving" spellcheck="false" autocomplete="off" /><button type="button" class="secondary-button" :disabled="saving || choosing" @click="chooseDirectory('parent')">选择位置…</button></div></div>
        <p class="field-help">yoro 会在此位置创建 <code>remote_configs</code> 和 <code>local_configs</code>。</p>
        <button v-if="parentPath !== context.defaultParentPath" type="button" class="text-button use-default" :disabled="saving" @click="parentPath = context.defaultParentPath">使用默认位置 {{ context.defaultParentPath }}</button>
      </template>
      <template v-else>
        <div class="path-field"><label for="remote-path">共享配置目录</label><div class="path-control"><input id="remote-path" v-model="remotePath" placeholder="选择你的共享配置文件夹" :disabled="saving" spellcheck="false" autocomplete="off" /><button type="button" class="secondary-button" :disabled="saving || choosing" @click="chooseDirectory('remote')">选择文件夹…</button></div></div>
        <p class="field-help">这些配置可以进入工作区的 Git 提交。请勿放入密钥或个人凭据。</p>
        <div class="path-field"><label for="local-path">本机配置目录</label><div class="path-control"><input id="local-path" v-model="localPath" placeholder="选择你的本机配置文件夹" :disabled="saving" spellcheck="false" autocomplete="off" /><button type="button" class="secondary-button" :disabled="saving || choosing" @click="chooseDirectory('local')">选择文件夹…</button></div></div>
        <p class="field-help">本机目录须位于 Git 工作区之外。yoro 会记住这两个位置。</p>
      </template>

      <label for="repository-url">Git 远程仓库 URL（可选）<input id="repository-url" v-model="repositoryUrl" :disabled="saving" placeholder="https://github.com/用户名/仓库.git 或 git@github.com:用户名/仓库.git" spellcheck="false" autocomplete="off" aria-describedby="repository-help" /></label>
      <p id="repository-help" class="field-help">支持 HTTPS 和 SSH 地址，用于共享配置仓库，可稍后填写。此处仅保存地址，不会自动下载、提交或推送。请避免将隐私内容放在共享配置中。</p>

      <div v-if="preview" class="workspace-preview" aria-live="polite">
        <p class="preview-caption">{{ mode === 'create' ? '将创建并使用' : '将使用以下目录' }}</p>
        <dl class="directory-pair"><div><dt><span class="folder-mark" aria-hidden="true">↗</span>共享配置</dt><dd>{{ preview.remotePath }}</dd></div><div><dt><span class="folder-mark local-mark" aria-hidden="true">⌂</span>本机配置</dt><dd>{{ preview.localPath }}</dd></div></dl>
        <p class="field-help">Git 远程仓库：{{ preview.repositoryUrl || '远程仓库未配置（仅本地使用）' }}</p>
        <p v-if="newFiles.length" class="field-help">将在缺少配置的目录中创建空的 <code>install.conf.yaml</code>。</p>
        <details v-if="newFiles.length" class="file-preview"><summary>查看将创建的配置文件</summary><div v-for="file in newFiles" :key="file.path"><p class="path">{{ file.path }}</p><pre>{{ file.content }}</pre></div></details>
        <p v-else class="field-help">已有配置文件将直接使用。</p>
        <p v-for="notice in preview.notices" :key="notice" class="field-help">{{ notice }}</p>
      </div>
      <p v-if="checking" class="field-help" role="status">正在检查目录…</p>
      <p v-if="error" class="error" role="alert">{{ error }} <button v-if="mode === 'create' && errorCode === 'WORKSPACE_CONFLICT' && !preview && !checking" type="button" class="text-button" :disabled="saving || choosing" @click="useExistingDirectories">使用已有目录</button></p>
      <div class="setup-actions"><button type="submit" :disabled="saving || checking || !preview">{{ saving ? '正在准备工作区…' : mode === 'create' ? '创建并使用工作区' : '使用已有目录' }}</button><span class="field-help">保存后进入工作区概览。</span></div>
    </form>
  </section>
</template>
