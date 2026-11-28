# Sourced into the per-job Bash script. Only directory preparation runs in the TTY.
owned_brew_directory() {
  local mode
  [[ ! -L $1 && -d $1 && -O $1 && -w $1 && -x $1 ]] || return 1
  mode=$(/usr/bin/stat -c '%a' -- "$1") || return 1
  (( (8#$mode & 022) == 0 ))
}

protected_brew_parent() {
  local metadata
  [[ ! -L $1 && -d $1 ]] || return 1
  metadata=$(/usr/bin/stat -c '%u %a' -- "$1") || return 1
  [[ ${metadata%% *} == 0 ]] && (( (8#${metadata#* } & 022) == 0 ))
}

# Return 0 when ready, 1 for a missing directory requiring authorization,
# and 73 for a conflicting path. Never adopt an existing directory.
brew_prefix_state() {
  local parent=/home/linuxbrew prefix=/home/linuxbrew/.linuxbrew conflict=/home
  if protected_brew_parent /home; then
    conflict=$parent
    if [[ -L $parent ]]; then printf 'Homebrew 目录为符号链接：%s。\n' "$parent" >&2; return 73; fi
    if [[ ! -e $parent ]]; then return 1; fi
    if owned_brew_directory "$parent" || protected_brew_parent "$parent"; then
      conflict=$prefix
      if owned_brew_directory "$prefix"; then return 0; fi
      if [[ ! -e $prefix && ! -L $prefix ]]; then
        if owned_brew_directory "$parent"; then
          if /usr/bin/mkdir -m 0755 -- "$prefix" || owned_brew_directory "$prefix"; then return 0; fi
          printf '无法创建 Homebrew 目录：%s。\n' "$prefix" >&2
          return 73
        fi
        return 1
      fi
    fi
  fi
  printf 'Homebrew 目录存在权限、属主或符号链接冲突，请检查 %s。\n' "$conflict" >&2
  return 73
}

create_brew_prefix() {
  # A staging entry cannot be renamed by its owner: rename/unlink require write
  # access to the containing directory, which protected_brew_parent rejects.
  local parent=/home/linuxbrew prefix=/home/linuxbrew/.linuxbrew staging status
  local sudo=(/usr/bin/sudo)
  if [[ ${1:-} == background ]]; then sudo+=(-n); fi
  brew_prefix_state && return 0
  status=$?; [[ $status == 1 ]] || return "$status"
  printf '%s\n' 'yoro 需要管理员授权来创建 /home/linuxbrew/.linuxbrew。可按 Ctrl+C 取消。' >&2
  if [[ ${1:-} != background ]] && ! /usr/bin/sudo -n -v 2>/dev/null; then
    brew_invalidate_sudo=1
  fi
  "${sudo[@]}" -v || { printf '%s\n' '未获得 sudo 授权。可从桌面安装按钮重试。' >&2; return 77; }
  if [[ ! -e $parent ]]; then
    "${sudo[@]}" /usr/bin/mkdir -m 0755 -- "$parent" || protected_brew_parent "$parent" || return 73
  fi
  protected_brew_parent "$parent" || return 73
  # Stage under a root-controlled parent. Publish without replacing anything,
  # including a prefix another installation created during authentication.
  staging=$("${sudo[@]}" /usr/bin/mktemp -d "$parent/.yoro-brew-XXXXXXXXXX") || return 73
  [[ $staging =~ ^/home/linuxbrew/\.yoro-brew-[[:alnum:]]{10}$ ]] || return 73
  if "${sudo[@]}" /usr/bin/chown -- "+$UID" "$staging" &&
     /usr/bin/chmod 0755 -- "$staging" &&
     "${sudo[@]}" /usr/bin/mv -nT -- "$staging" "$prefix" && owned_brew_directory "$prefix"; then
    status=0
  else
    status=73
  fi
  if [[ -d $staging ]]; then "${sudo[@]}" /usr/bin/rmdir -- "$staging" || return 73; fi
  return "$status"
}

# Only the terminal holding this attempt's lock may authenticate. A launcher
# can exit before its terminal starts, or leave a window open after it finishes.
run_brew_auth_attempt() (
  case ${1:-} in gnome-terminal|ptyxis|konsole|xterm) ;; *) exit 64 ;; esac
  cd -- "$YORO_INSTALL_DIR/auth-$1" || exit 69
  exec 9<>lock || exit 74
  /usr/bin/flock -n 9 || exit 69
  [[ -f pending && ! -e started ]] || exit 69
  : > started || exit 74
  trap 'if [[ ${brew_invalidate_sudo:-0} == 1 ]]; then /usr/bin/sudo -k || :; fi' EXIT
  status=0
  create_brew_prefix || status=$?
  printf '%s\n' "$status" > result.tmp && /usr/bin/mv -T -- result.tmp result || exit 74
  exit "$status"
)

# Revoke before fallback, under the same lock used by the terminal. If the
# terminal owns it, wait for the operation rather than reporting cancellation.
revoke_brew_attempt() (
  exec 8<>"$1/lock" || exit 74
  /usr/bin/flock -n -E 75 8 || exit $?
  /usr/bin/rm -f -- "$1/pending" || exit 74
)

request_brew_terminal() {
  if [[ -z ${DISPLAY:-}${WAYLAND_DISPLAY:-} ]]; then
    printf '%s\n' '找不到图形会话，无法打开系统认证终端。' >&2
    return 69
  fi
  local command=(/bin/bash "$YORO_INSTALL_DIR/install.command" --prepare-linuxbrew)
  local terminal terminal_pid terminal_status deadline attempt name status
  local args=()
  for terminal in /usr/bin/gnome-terminal /usr/bin/ptyxis /usr/bin/konsole /usr/bin/xterm; do
    [[ -x $terminal ]] || continue
    case ${terminal##*/} in
      gnome-terminal) args=(--wait --) ;;
      ptyxis) args=(--standalone --) ;;
      konsole) args=(--separate -e) ;;
      xterm) args=(-e) ;;
    esac
    name=${terminal##*/}
    attempt=$YORO_INSTALL_DIR/auth-$name
    /usr/bin/mkdir -m 700 -- "$attempt" || return 74
    : > "$attempt/lock" && : > "$attempt/pending" || return 74
    "$terminal" "${args[@]}" "${command[@]}" "$name" >> "$YORO_INSTALL_DIR/terminal.log" 2>&1 &
    terminal_pid=$!
    deadline=$((SECONDS + 30))
    while :; do
      if [[ -f $attempt/result ]]; then
        read -r status < "$attempt/result" || return 74
        [[ $status =~ ^[0-9]+$ && $status -le 255 ]] || return 74
        return "$status"
      fi
      if [[ ! -e $attempt/started && $SECONDS -lt $deadline ]]; then
        if [[ -n $terminal_pid ]] && ! kill -0 "$terminal_pid" 2>/dev/null; then
          terminal_status=0
          wait "$terminal_pid" || terminal_status=$?
          terminal_pid=
          (( terminal_status == 0 )) || deadline=$SECONDS
        fi
      fi
      if [[ -e $attempt/started || $SECONDS -ge $deadline ]]; then
        status=0
        revoke_brew_attempt "$attempt" || status=$?
        case $status in
          0) [[ ! -f $attempt/result ]] || continue
             if [[ -e $attempt/started ]]; then
               printf '%s\n' '认证终端已退出，未收到安装目录准备结果。请重试。' >&2
               return 69
             fi
             break ;;
          75) ;; # Authentication or directory preparation is still running.
          *) return "$status" ;;
        esac
      fi
      /usr/bin/sleep 0.1
    done
  done
  printf '%s\n' '无法启动系统认证终端。' >&2
  return 69
}

prepare_linuxbrew() {
  local status
  if (( UID == 0 )); then printf '%s\n' '请以普通用户身份安装 Homebrew。' >&2; return 77; fi
  brew_prefix_state && return 0
  status=$?; [[ $status == 1 ]] || return "$status"
  if /usr/bin/sudo -n -v 2>/dev/null; then
    create_brew_prefix background || return $?
  elif [[ ${YORO_INSTALL_ORIGIN:-} == desktop ]]; then
    request_brew_terminal || return $?
  else
    create_brew_prefix background || return $?
  fi
  owned_brew_directory /home/linuxbrew/.linuxbrew || return 73
}
