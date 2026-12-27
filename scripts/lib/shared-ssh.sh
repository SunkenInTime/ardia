share_ssh() {
  local folder=${XDG_CACHE_HOME:-$HOME/.cache}/ardia-ssh socket
  mkdir -p "$folder" && chmod 700 "$folder" || return 1
  socket="ControlPath=\"${folder//%/%%}/$1\""
  shared_ssh=(-F none -o "$socket")
  ssh "${shared_ssh[@]}" -O check "$1" >/dev/null 2>&1 && return 0
  ssh -T -o BatchMode=yes -o ConnectTimeout=5 -o ServerAliveInterval=5 -o ServerAliveCountMax=4 \
    -o ControlMaster=auto -o "$socket" -o ControlPersist=600 "$1" true </dev/null >/dev/null
}
