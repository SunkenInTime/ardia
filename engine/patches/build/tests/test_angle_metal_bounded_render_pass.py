from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import unittest

REPO = Path(__file__).resolve().parents[4]
PATCHES = REPO / 'engine/patches'
METAL = 'third_party/angle/src/libANGLE/renderer/metal/'

FIXTURE = r"""
#include <cassert>
#include <cstddef>
#include <cstdint>
#include <new>
#include <vector>

template <class T> struct Refusing {
  using value_type = T;
  Refusing() = default;
  template <class U> Refusing(const Refusing<U>&) {}
  T* allocate(size_t count) {
    if (count > (size_t{128} << 20)) throw std::bad_alloc();
    return static_cast<T*>(::operator new(count * sizeof(T)));
  }
  void deallocate(T* pointer, size_t) { ::operator delete(pointer); }
  bool operator==(const Refusing&) const { return true; }
};

namespace mtl {
enum CommandBufferFinishOperation { NoWait };
@LIMIT@
struct RenderCommandEncoder {
  std::vector<uint8_t, Refusing<uint8_t>> mCommands;
  size_t largest = 0;
  bool open = false;
  bool valid() const { return open; }
  size_t commandStreamSize() const { return mCommands.size(); }
  void record(size_t bytes) {
    static const uint8_t command[256] = {};
    mCommands.insert(mCommands.end(), command, command + bytes);
    if (mCommands.size() > largest) largest = mCommands.size();
  }
};
}

struct ContextMtl {
  mtl::RenderCommandEncoder mRenderEncoder;
  int flushes = 0;
  void flushCommandBuffer(mtl::CommandBufferFinishOperation) {
    ++flushes;
    mRenderEncoder.mCommands.clear();
    mRenderEncoder.open = false;
  }
  void flushIfRenderPassTooLarge();
  mtl::RenderCommandEncoder* openPass() {
    mRenderEncoder.open = true;
    return &mRenderEncoder;
  }
  mtl::RenderCommandEncoder* setupDraw() {
@SETUP_DRAW@
    return openPass();
  }
  mtl::RenderCommandEncoder* getRenderPassCommandEncoder() {
@RENDER_PASS@
    return openPass();
  }
};
@GUARD@

mtl::RenderCommandEncoder* ensureRenderPassStarted(ContextMtl* contextMtl) {
@ENSURE_STARTED@
  return contextMtl->openPass();
}

int main() {
  ContextMtl context;
  for (int draw = 0; draw < 2000; ++draw) context.setupDraw()->record(40);
  assert(context.flushes == 0);

  for (int draw = 0; draw < 10000000; ++draw) context.setupDraw()->record(40);
  for (int clear = 0; clear < 2000000; ++clear) ensureRenderPassStarted(&context)->record(200);
  for (int copy = 0; copy < 2000000; ++copy) context.getRenderPassCommandEncoder()->record(200);
  assert(context.flushes > 0);
  assert(context.mRenderEncoder.largest <= (size_t{32} << 20));
}
"""


def patched_metal_source():
    lines = []
    for entry in (PATCHES / 'series').read_text().splitlines():
        fields = entry.split()
        if len(fields) < 2 or fields[0] != 'chromium':
            continue
        if len(fields) > 2 and 'mac' not in fields[2].split(','):
            continue
        inside = False
        for line in (PATCHES / fields[1]).read_text().splitlines():
            if line.startswith('+++ '):
                inside = line[4:].startswith('b/' + METAL)
            elif inside and line.startswith((' ', '+')):
                lines.append(line[1:])
    return '\n'.join(lines) + '\n'


def found(pattern, source):
    match = re.search(pattern, source, re.DOTALL)
    return match.group(1) if match else ''


class AngleMetalBoundedRenderPassTests(unittest.TestCase):
    def test_a_pass_that_is_never_presented_stays_bounded(self):
        compiler = shutil.which('c++') or shutil.which('clang++')
        self.assertIsNotNone(compiler, 'needs a C++ compiler')
        source = patched_metal_source()
        parts = {
            '@LIMIT@': r'(constexpr size_t kMaxRenderPassCommandStreamSize = [^;]+;)',
            '@GUARD@': r'(void ContextMtl::flushIfRenderPassTooLarge\(\)\n\{\n.*?\n\}\n)',
            '@SETUP_DRAW@': r'bool \*isNoOp\)\n\{\n((?:    [^\n]*\n)*?)    ANGLE_TRY\(setupDrawImpl\(',
            '@RENDER_PASS@': r'getRenderPassCommandEncoder\(const mtl::RenderPassDesc &desc\)\n\{\n'
                             r'((?:    [^\n]*\n)*?)    if \(hasStartedRenderPass\(desc\)\)',
            '@ENSURE_STARTED@': r'ContextMtl \*contextMtl = mtl::GetImpl\(context\);\n((?:    [^\n]*\n|\n)*?)'
                                r'    mtl::RenderCommandEncoder \*encoder = contextMtl->getRenderCommandEncoder\(\);',
        }
        program = FIXTURE
        for marker, pattern in parts.items():
            program = program.replace(marker, found(pattern, source))
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'pass.cc'
            path.write_text(program)
            binary = Path(directory) / 'pass'
            subprocess.run([compiler, '-std=c++20', '-O1', '-UNDEBUG', '-Wall', '-Werror', path, '-o', binary], check=True)
            run = subprocess.run([binary], capture_output=True, text=True)
        self.assertEqual(run.returncode, 0, 'a render pass grew until its allocation was refused\n' + run.stderr)


if __name__ == '__main__':
    unittest.main()
