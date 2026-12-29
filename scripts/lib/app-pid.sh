pid_of_executable() {
  ps -axww -o pid=,ppid=,command= 2>/dev/null |
    EXE="$1" awk '
      { pid = $1; ppid = $2; sub(/^ *[0-9]+ +[0-9]+ /, "") }
      $0 == ENVIRON["EXE"] || index($0, ENVIRON["EXE"] " ") == 1 { pids[++count] = pid; parent[pid] = ppid }
      END { for (i = 1; i <= count; i++) if (!(parent[pids[i]] in parent)) found = pids[i]; if (found != "") print found }'
}
