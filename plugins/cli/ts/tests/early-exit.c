#include <fcntl.h>
#include <spawn.h>
#include <stdlib.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

static void note_ended(void) {
  const char *path = getenv("EARLY_EXIT_NOTE");
  int fd = path == NULL ? -1 : open(path, O_WRONLY | O_APPEND | O_CLOEXEC);
  if (fd < 0) return;
  ssize_t wrote = write(fd, "x", 1);
  (void)wrote;
  close(fd);
}

static int spawn_until_ended(pid_t *pid, const char *path, const posix_spawn_file_actions_t *actions, const posix_spawnattr_t *attributes, char *const argv[], char *const envp[]) {
  pid_t started = 0;
  int failed = posix_spawn(&started, path, actions, attributes, argv, envp);
  if (pid != NULL) *pid = started;
  for (int waited = 0; failed == 0 && waited < 5000; waited++) {
    siginfo_t info = {0};
    if (waitid(P_PID, (id_t)started, &info, WEXITED | WNOHANG | WNOWAIT) != 0) break;
    if (info.si_pid == started) {
      note_ended();
      break;
    }
    nanosleep(&(struct timespec){0, 1000000}, NULL);
  }
  return failed;
}

__attribute__((used, section("__DATA,__interpose"))) static const struct {
  const void *replacement;
  const void *original;
} interposed = {(const void *)spawn_until_ended, (const void *)posix_spawn};
