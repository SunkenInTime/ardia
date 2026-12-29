#include <glib.h>
#include <unistd.h>

#include <cassert>
#include <cstdint>
#include <iostream>

#include "ardia/linux/ac_linux_fd_watch.h"

namespace {

using ardiacore::linux_app::LinuxFdWatchRegistry;

struct ReadState {
  int calls = 0;
  uint32_t last_bits = 0;
  int32_t last_fd = -1;
  bool drain = true;
};

void ARDIA_CALL OnReadable(void* ctx, int32_t fd, uint32_t ready) {
  auto* state = static_cast<ReadState*>(ctx);
  state->calls += 1;
  state->last_bits = ready;
  state->last_fd = fd;
  if (state->drain) {
    char byte = 0;
    const ssize_t n = ::read(fd, &byte, 1);
    (void)n;
  }
}

struct WriteState {
  int calls = 0;
  uint32_t last_bits = 0;
};

void ARDIA_CALL OnWritable(void* ctx, int32_t, uint32_t ready) {
  auto* state = static_cast<WriteState*>(ctx);
  state->calls += 1;
  state->last_bits = ready;
}

struct UnwatchState {
  LinuxFdWatchRegistry* registry = nullptr;
  uint64_t id = 0;
  int calls = 0;
};

void ARDIA_CALL OnUnwatchSelf(void* ctx, int32_t, uint32_t) {
  auto* state = static_cast<UnwatchState*>(ctx);
  state->calls += 1;
  state->registry->Unwatch(state->id);
}

struct StopAllState {
  LinuxFdWatchRegistry* registry = nullptr;
  int calls = 0;
};

void ARDIA_CALL OnStopAll(void* ctx, int32_t, uint32_t) {
  auto* state = static_cast<StopAllState*>(ctx);
  state->calls += 1;
  state->registry->StopAll();
}

void PumpContext(GMainContext* context, int rounds) {
  for (int i = 0; i < rounds; ++i) {
    if (!g_main_context_iteration(context, FALSE)) {
      break;
    }
  }
}

void TestReadableWritableAndHup(GMainContext* context) {
  int fds[2] = {-1, -1};
  assert(::pipe(fds) == 0);

  LinuxFdWatchRegistry registry;
  assert(registry.Watch(-1, ARDIA_ENGINE_FD_READABLE, &OnReadable, nullptr) == 0);
  assert(registry.Watch(fds[0], 0, &OnReadable, nullptr) == 0);
  assert(registry.Watch(fds[0], ARDIA_ENGINE_FD_READABLE, nullptr, nullptr) == 0);

  ReadState read_state;
  const uint64_t read_id = registry.Watch(
      fds[0], ARDIA_ENGINE_FD_READABLE, &OnReadable, &read_state);
  assert(read_id != 0);
  assert(registry.Count() == 1);

  PumpContext(context, 4);
  assert(read_state.calls == 0);

  const char msg = 'x';
  assert(::write(fds[1], &msg, 1) == 1);
  PumpContext(context, 4);
  assert(read_state.calls == 1);
  assert(read_state.last_fd == fds[0]);
  assert((read_state.last_bits & ARDIA_ENGINE_FD_READABLE) != 0);

  assert(::write(fds[1], &msg, 1) == 1);
  PumpContext(context, 4);
  assert(read_state.calls == 2);

  WriteState write_state;
  const uint64_t write_id = registry.Watch(
      fds[1], ARDIA_ENGINE_FD_WRITABLE, &OnWritable, &write_state);
  assert(write_id != 0);
  PumpContext(context, 1);
  assert(write_state.calls == 1);
  assert((write_state.last_bits & ARDIA_ENGINE_FD_WRITABLE) != 0);
  registry.Unwatch(write_id);

  read_state.drain = false;
  assert(::close(fds[1]) == 0);
  fds[1] = -1;
  PumpContext(context, 1);
  assert(read_state.calls == 3);
  assert(read_state.last_bits == ARDIA_ENGINE_FD_READABLE);

  registry.Unwatch(read_id);
  assert(registry.Count() == 0);
  assert(::close(fds[0]) == 0);
}

void TestCallbackUnwatch(GMainContext* context) {
  int fds[2] = {-1, -1};
  assert(::pipe(fds) == 0);
  const char msg = 'u';
  assert(::write(fds[1], &msg, 1) == 1);

  LinuxFdWatchRegistry registry;
  UnwatchState state;
  state.registry = &registry;
  state.id = registry.Watch(
      fds[0], ARDIA_ENGINE_FD_READABLE, &OnUnwatchSelf, &state);
  assert(state.id != 0);

  PumpContext(context, 4);
  assert(state.calls == 1);
  assert(registry.Count() == 0);

  PumpContext(context, 4);
  assert(state.calls == 1);

  assert(::close(fds[0]) == 0);
  assert(::close(fds[1]) == 0);
}

void TestCallbackStopAll(GMainContext* context) {
  int pipe_a[2] = {-1, -1};
  int pipe_b[2] = {-1, -1};
  assert(::pipe(pipe_a) == 0);
  assert(::pipe(pipe_b) == 0);
  const char msg = 's';
  assert(::write(pipe_a[1], &msg, 1) == 1);
  assert(::write(pipe_b[1], &msg, 1) == 1);

  LinuxFdWatchRegistry registry;
  StopAllState state;
  state.registry = &registry;
  assert(registry.Watch(pipe_a[0], ARDIA_ENGINE_FD_READABLE, &OnStopAll,
                        &state) != 0);
  assert(registry.Watch(pipe_b[0], ARDIA_ENGINE_FD_READABLE, &OnStopAll,
                        &state) != 0);
  assert(registry.Count() == 2);

  PumpContext(context, 4);
  assert(registry.Count() == 0);
  assert(state.calls == 1);

  PumpContext(context, 4);
  assert(state.calls == 1);

  assert(::close(pipe_a[0]) == 0);
  assert(::close(pipe_a[1]) == 0);
  assert(::close(pipe_b[0]) == 0);
  assert(::close(pipe_b[1]) == 0);
}

}

int main() {
  GMainContext* context = g_main_context_new();
  assert(context != nullptr);
  g_main_context_push_thread_default(context);

  TestReadableWritableAndHup(context);
  TestCallbackUnwatch(context);
  TestCallbackStopAll(context);

  g_main_context_pop_thread_default(context);
  g_main_context_unref(context);
  std::cout << "ok\n";
  return 0;
}
