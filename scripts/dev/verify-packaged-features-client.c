#include <errno.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

static const char *const READS[] = {"hello", "status", "features.status", "extensions.list"};

static int send_all(int fd, const char *text) {
  size_t left = strlen(text);
  while (left > 0) {
    ssize_t sent = write(fd, text, left);
    if (sent < 0 && errno == EINTR) continue;
    if (sent <= 0) return 0;
    text += sent;
    left -= (size_t)sent;
  }
  return 1;
}

int main(int argc, char **argv) {
  if (argc != 2) return 64;
  int known = 0;
  for (size_t i = 0; i < sizeof READS / sizeof *READS; i++) known |= strcmp(argv[1], READS[i]) == 0;
  if (!known) return 64;
  struct sockaddr_un address = {.sun_family = AF_UNIX};
  if (strlen(CONTROL_SOCKET) >= sizeof address.sun_path) return 65;
  strcpy(address.sun_path, CONTROL_SOCKET);
  int fd = socket(AF_UNIX, SOCK_STREAM, 0);
  if (fd < 0 || connect(fd, (struct sockaddr *)&address, sizeof address) != 0) return 69;
  char request[128];
  snprintf(request, sizeof request, "{\"id\":1,\"method\":\"hello\",\"params\":{\"protocol\":%d}}\n", CONTROL_PROTOCOL);
  if (!send_all(fd, request)) return 74;
  if (strcmp(argv[1], "hello") != 0) {
    snprintf(request, sizeof request, "{\"id\":2,\"method\":\"%s\",\"params\":{}}\n", argv[1]);
    if (!send_all(fd, request)) return 74;
  }
  char buffer[65536];
  for (;;) {
    ssize_t got = read(fd, buffer, sizeof buffer);
    if (got < 0 && errno == EINTR) continue;
    if (got <= 0) return 0;
    if (fwrite(buffer, 1, (size_t)got, stdout) != (size_t)got || fflush(stdout) != 0) return 74;
  }
}
