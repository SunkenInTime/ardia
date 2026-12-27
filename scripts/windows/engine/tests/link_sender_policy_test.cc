#include "ardia/win/link_sender_policy.h"

#include <cassert>
#include <iostream>

int main() {
  using ardia_win::link_sender::AppThatSent;
  const wchar_t kArdia[] = L"C:\\Programs\\Ardia\\Ardia.exe";
  assert(AppThatSent(L"C:\\Users\\a\\slack\\Slack.exe", kArdia) ==
         L"slack.exe");
  assert(AppThatSent(L"slack.exe", kArdia) == L"slack.exe");
  assert(AppThatSent(L"C:\\Windows\\Explorer.EXE", kArdia).empty());
  assert(AppThatSent(L"C:\\Windows\\System32\\rundll32.exe", kArdia).empty());
  assert(AppThatSent(L"D:\\Old\\ardia.exe", kArdia).empty());
  assert(AppThatSent(L"", kArdia).empty());
  std::cout << "link sender policy: ok\n";
}
