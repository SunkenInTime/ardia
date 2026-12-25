#include "ardia/linux/ac_linux_core_dump_policy.h"

#include <sys/stat.h>

#include <cassert>
#include <fstream>
#include <iterator>
#include <string>

namespace {

using namespace ardiacore::linux_core_dumps;

void TestWhichFilterAProcessGets() {
  assert(FilterWithoutMemory("00000033\n", "") == "0x10");
  assert(FilterWithoutMemory("00000033", "") == "0x10");
  assert(FilterWithoutMemory("00000031\n", "") == "0x10");
  assert(FilterWithoutMemory("00000023\n", "") == "0x0");
  assert(FilterWithoutMemory("00000033\n", "off") == "0x10");
  for (const char* reduced : {"00000010\n", "00000000\n"}) {
    assert(!FilterWithoutMemory(reduced, ""));
  }
  for (const char* asks_for_more : {"0000007f\n", "000001ff\n", "00000040\n", "ffffffff\n"}) {
    assert(!FilterWithoutMemory(asks_for_more, ""));
  }
  assert(!FilterWithoutMemory("00000033\n", "full"));
  for (const char* unreadable : {"", "\n", "0x33\n", "33 \n", "-1\n", "000000033\n", "0000003G\n", "33\n33\n"}) {
    assert(!FilterWithoutMemory(unreadable, ""));
  }
}

std::string Contents(const std::string& path) {
  std::ifstream file(path);
  return {std::istreambuf_iterator<char>(file), std::istreambuf_iterator<char>()};
}

std::string After(const std::string& path, const std::string& before, const char* wanted) {
  std::ofstream(path, std::ios::trunc) << before;
  KeepMemoryOutOfCoreDumps(path.c_str(), wanted);
  return Contents(path);
}

void TestWritingIt(const std::string& folder) {
  const std::string setting = folder + "/coredump_filter";
  assert(After(setting, "00000033\n", "").starts_with("0x10"));
  assert(After(setting, "00000033\n", "full") == "00000033\n");
  assert(After(setting, "0000007f\n", "") == "0000007f\n");
  assert(After(setting, "", "").empty());
  std::ofstream(setting, std::ios::trunc) << "00000033\n";
  assert(chmod(setting.c_str(), 0400) == 0);
  if (geteuid() != 0) {
    KeepMemoryOutOfCoreDumps(setting.c_str(), "");
    assert(Contents(setting) == "00000033\n");
  }
  KeepMemoryOutOfCoreDumps((folder + "/missing").c_str(), "");
  assert(access((folder + "/missing").c_str(), F_OK) != 0);
  KeepMemoryOutOfCoreDumps(folder.c_str(), "");
}

#if defined(__linux__)
void TestThisProcess() {
  KeepMemoryOutOfCoreDumps(kFilterOfThisProcess, "full");
  const std::string before = Contents(kFilterOfThisProcess);
  const auto expected = FilterWithoutMemory(before, "");
  KeepMemoryOutOfCoreDumps(kFilterOfThisProcess, "");
  const std::string after = Contents(kFilterOfThisProcess);
  assert(expected ? ParseFilter(after) == (*expected == "0x10" ? 0x10u : 0x0u) : after == before);
}
#endif

}

int main(int, char** argv) {
  TestWhichFilterAProcessGets();
  TestWritingIt(argv[1]);
#if defined(__linux__)
  TestThisProcess();
#endif
}
