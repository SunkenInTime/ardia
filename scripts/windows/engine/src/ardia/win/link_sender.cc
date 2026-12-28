#include "ardia/win/link_sender.h"

#include <windows.h>

#include <memory>
#include <string>

#include "ardia/win/link_sender_policy.h"
#include "base/command_line.h"
#include "base/file_version_info.h"
#include "base/files/file_path.h"
#include "base/process/process.h"
#include "base/process/process_handle.h"
#include "base/strings/utf_string_conversions.h"

namespace ardia_win {

namespace {

constexpr char kSenderSwitch[] = "ardia-opened-by";
constexpr char kSenderNameSwitch[] = "ardia-opened-by-name";

std::wstring ProgramOf(HANDLE process) {
  std::wstring path(32768, L'\0');
  DWORD length = static_cast<DWORD>(path.size());
  if (!::QueryFullProcessImageNameW(process, 0, path.data(), &length)) {
    return std::wstring();
  }
  path.resize(length);
  return path;
}

std::wstring ParentProgram() {
  const base::Process parent = base::Process::OpenWithAccess(
      base::GetParentProcessId(base::GetCurrentProcessHandle()),
      PROCESS_QUERY_LIMITED_INFORMATION);
  if (!parent.IsValid() ||
      parent.CreationTime() > base::Process::Current().CreationTime()) {
    return std::wstring();
  }
  return ProgramOf(parent.Handle());
}

}

void NoteLinkSender(base::CommandLine* command_line) {
  command_line->RemoveSwitch(kSenderSwitch);
  command_line->RemoveSwitch(kSenderNameSwitch);
  const std::wstring program = ParentProgram();
  const std::wstring app = link_sender::AppThatSent(
      program, ProgramOf(base::GetCurrentProcessHandle()));
  if (app.empty()) {
    return;
  }
  const base::FilePath path(program);
  std::wstring name = path.BaseName().RemoveExtension().value();
  const std::unique_ptr<FileVersionInfo> version =
      FileVersionInfo::CreateFileVersionInfo(path);
  if (version && !version->file_description().empty()) {
    name = base::UTF16ToWide(version->file_description());
  }
  command_line->AppendSwitchNative(kSenderSwitch, app);
  command_line->AppendSwitchNative(kSenderNameSwitch, name);
}

base::DictValue LinkSender(const base::CommandLine& command_line) {
  base::DictValue sender;
  sender.Set("bundleId", base::WideToUTF8(
                             command_line.GetSwitchValueNative(kSenderSwitch)));
  sender.Set("appName", base::WideToUTF8(command_line.GetSwitchValueNative(
                            kSenderNameSwitch)));
  return sender;
}

}
