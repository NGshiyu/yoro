<script setup lang="ts">
import { onMounted, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'
import { workspaceError, type ActiveWorkspace, type WorkspacePreview, type WorkspaceRequest } from './workspace'
import { changeLabel } from './copy'
import { sshHostLabel, type SshConnectionInfo, type SshConnectivity, type SshImportResult } from './ssh'

const props = defineProps<{ workspace: ActiveWorkspace; homePath: string }>()
const emit = defineEmits<{ saved: [workspace: ActiveWorkspace] }>()
const url = ref(props.workspace.repositoryUrl ?? '')
const busy = ref(false)
const error = ref('')
const status = ref('')
const preview = ref<WorkspacePreview | null>(null)
const sshBusy = ref(false)
const sshError = ref('')
const sshStatus = ref('')
const sshHosts = ref<string[]>([])
const selectedSshHost = ref('')
const sshConnectivity = ref<SshConnectivity | null>(null)
const sshInfo = ref<SshConnectionInfo | null>(null)
const sshInfoChecking = ref(false)
let sshInfoRequest = 0
let sshCheckRequest = 0
const connectivityLabel = '\u8fde\u901a\u6027'

watch(selectedSshHost, () => {
  sshConnectivity.value = null
  void refreshSshInfo()
})

watch(() => props.workspace, workspace => {
  url.value = workspace.repositoryUrl ?? ''
  preview.value = null
  sshConnectivity.value = null
})
watch(url, () => {
  preview.value = null
  status.value = ''
  error.value = ''
  sshConnectivity.value = null
})

async function refreshSshHosts() {
  try {
    sshHosts.value = await invoke<string[]>('list_ssh_hosts')
    if (!sshHosts.value.includes(selectedSshHost.value)) {
      selectedSshHost.value = sshHosts.value.includes('github.com') ? 'github.com' : sshHosts.value[0] ?? ''
    } else {
      await refreshSshInfo()
    }
  } catch (cause) {
    sshError.value = workspaceError(cause)
  }
}

async function refreshSshInfo() {
  const request = ++sshInfoRequest
  const host = selectedSshHost.value
  sshInfo.value = null
  sshError.value = ''
  if (!host) return
  sshInfoChecking.value = true
  try {
    const result = await invoke<SshConnectionInfo>('inspect_ssh_connection', { host })
    if (request === sshInfoRequest) sshInfo.value = result
  } catch (cause) {
    if (request === sshInfoRequest) sshError.value = workspaceError(cause)
  } finally {
    if (request === sshInfoRequest) sshInfoChecking.value = false
  }
}

async function configureSsh() {
  if (sshBusy.value) return
  sshError.value = ''
  sshStatus.value = ''
  sshConnectivity.value = null
  try {
    const selected = await open({
      title: '选择 SSH 配置、公钥或私钥',
      multiple: true,
      directory: false,
      defaultPath: props.homePath || undefined,
    })
    if (!selected) return
    const paths = Array.isArray(selected) ? selected : [selected]
    if (!paths.length) return
    sshBusy.value = true
    const result = await invoke<SshImportResult>('import_ssh_files', { paths })
    await refreshSshHosts()
    sshStatus.value = `已处理 ${result.files.length} 个 SSH 文件，并链接到 ~/.ssh。`
  } catch (cause) {
    sshError.value = workspaceError(cause)
  } finally {
    sshBusy.value = false
  }
}

async function checkSsh() {
  if (!selectedSshHost.value || sshBusy.value) return
  sshBusy.value = true
  sshError.value = ''
  sshStatus.value = ''
  sshConnectivity.value = null
  const currentRequest = ++sshCheckRequest
  try {
    await refreshSshInfo()
    if (currentRequest !== sshCheckRequest) return
    const host = selectedSshHost.value
    const ssh = await invoke<SshConnectivity>('check_ssh_connectivity', { host })
    if (currentRequest !== sshCheckRequest) return
    sshConnectivity.value = ssh
  } catch (cause) {
    if (currentRequest === sshCheckRequest) {
      sshError.value = workspaceError(cause)
    }
  } finally {
    if (currentRequest === sshCheckRequest) {
      sshBusy.value = false
    }
  }
}

function request(): WorkspaceRequest {
  return {
    mode: 'existing', parentPath: null,
    remotePath: props.workspace.remotePath, localPath: props.workspace.localPath,
    repositoryUrl: url.value.trim(),
  }
}

async function submit() {
  if (busy.value) return
  busy.value = true
  error.value = ''
  status.value = ''
  try {
    if (!preview.value) {
      preview.value = await invoke<WorkspacePreview>('preview_workspace_setup', { request: request() })
    } else {
      const workspace = await invoke<ActiveWorkspace>('save_workspace_setup', {
        request: request(), planId: preview.value.planId,
      })
      preview.value = null
      emit('saved', workspace)
      status.value = workspace.repositoryUrl ? '远程仓库地址已保存。' : '远程仓库地址已清空，已停止 yoro 的远程状态检查。'
    }
  } catch (cause) {
    error.value = workspaceError(cause)
    preview.value = null
  } finally { busy.value = false }
}

onMounted(refreshSshHosts)
</script>

<template>
  <section class="card" aria-labelledby="repository-title">
    <h2 id="repository-title">Git 远程仓库</h2>
    <p class="field-help">支持 HTTPS 和 SSH 地址。清空并保存后，yoro 将停止检查远程状态。此地址用于工作区的共享配置仓库，请避免将隐私内容放在共享配置中。</p>
    <form @submit.prevent="submit">
      <label for="active-repository-url">远程仓库 URL（可选）
        <input id="active-repository-url" v-model="url" :disabled="busy"
          placeholder="https://github.com/用户名/仓库.git 或 git@github.com:用户名/仓库.git"
          spellcheck="false" autocomplete="off" aria-describedby="active-repository-help" />
      </label>
      <p id="active-repository-help" class="field-help">此操作仅保存地址，不会下载仓库、更改本地 origin、提交或推送文件。状态检查使用共享配置目录中已有的 Git 仓库。</p>
      <div class="ssh-config">
        <div class="ssh-config-heading">
          <div>
            <strong>SSH配置导入</strong>
            <p class="field-help">从任意位置选择 SSH 文件，复制到本机配置目录的 <span class="path">ssh/</span>，并软链接到 <span class="path">~/.ssh/</span>。不会覆盖已有文件或链接。</p>
          </div>
        </div>
        <div v-if="sshHosts.length" class="ssh-host-check">
          <label for="ssh-host">SSH {{ connectivityLabel }}检测</label>
          <div class="ssh-host-actions">
            <select id="ssh-host" v-model="selectedSshHost" :disabled="sshBusy">
              <option v-for="host in sshHosts" :key="host" :value="host">{{ sshHostLabel(host) }}</option>
            </select>
            <button type="button" class="secondary-button" :disabled="sshBusy" @click="checkSsh">检查{{ connectivityLabel }}</button>
          </div>
          <p class="field-help">GitHub、GitLab、Gitee 和 Bitbucket 使用 SSH 用户 <code>git</code>，由密钥识别平台账号。自建服务沿用仓库地址或 SSH config 中的用户。</p>
          <p v-if="sshInfoChecking" class="field-help" role="status">正在检查 SSH 配置和密钥…</p>
          <template v-else-if="sshInfo">
            <p class="field-help">测试目标：<code>{{ sshInfo.user }}@{{ sshInfo.hostname }}</code> · 端口 {{ sshInfo.port }}</p>
            <p class="note" :class="{ missing: sshInfo.keyStatus === 'missing' }" role="status">{{ sshInfo.keyMessage }}</p>
            <details class="field-help"><summary>查看检测命令</summary><code class="ssh-command">{{ sshInfo.command }}</code></details>
          </template>
          <p v-if="sshConnectivity" class="ssh-result" :class="sshConnectivity.status" role="status">
            <strong>SSH：{{ sshConnectivity.message }}</strong>
            <span v-if="sshConnectivity.detail">{{ sshConnectivity.detail }}</span>
          </p>
        </div>
        <p v-if="sshStatus" class="note" role="status">{{ sshStatus }}</p>
        <p v-if="sshError" class="error" role="alert">{{ sshError }}</p>
      </div>
      <div v-if="preview" class="workspace-preview">
        <p class="preview-caption">确认仓库配置</p>
        <dl class="directory-pair">
          <div><dt>共享配置目录</dt><dd>{{ preview.remotePath }}</dd></div>
          <div><dt>远程仓库 URL</dt><dd>{{ preview.repositoryUrl || '远程仓库未配置（仅本地使用）' }}</dd></div>
        </dl>
        <p v-for="change in preview.changes.filter(item => item.kind !== 'save_registration')" :key="change.path" class="field-help">{{ changeLabel(change.kind) }}：{{ change.path }}</p>
      </div>
      <div class="setup-actions">
        <button type="button" class="secondary-button" :disabled="busy || sshBusy" @click="configureSsh">SSH配置导入</button>
        <button type="submit" :disabled="busy">{{ busy ? '正在处理…' : preview ? '确认保存' : '检查并预览' }}</button>
        <button v-if="preview" type="button" class="text-button" :disabled="busy" @click="preview = null">取消</button>
      </div>
    </form>
    <p v-if="status" role="status" class="note">{{ status }}</p>
    <p v-if="error" role="alert" class="error">{{ error }}</p>
  </section>
</template>
