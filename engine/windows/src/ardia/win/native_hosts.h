#ifndef ARDIA_WIN_NATIVE_HOSTS_H_
#define ARDIA_WIN_NATIVE_HOSTS_H_

#include <windows.h>

#include <tlhelp32.h>

#include <algorithm>
#include <cstdint>
#include <cwchar>
#include <optional>
#include <string>
#include <utility>
#include <vector>

namespace ardia_win::native_hosts {

inline constexpr char kProcessType[] = "native-hosts-end";
inline constexpr char kBrowserSwitch[] = "browser-handle";
inline constexpr char kHostsSwitch[] = "host-handles";
inline constexpr DWORD kTimeToFinishMs = 2000;
inline constexpr DWORD kEndedExitCode = 1;
inline constexpr DWORD kHostAccess =
    SYNCHRONIZE | PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION;

class Handle {
 public:
  Handle() = default;
  explicit Handle(HANDLE handle)
      : handle_(handle == INVALID_HANDLE_VALUE ? nullptr : handle) {}
  Handle(Handle&& other) noexcept
      : handle_(std::exchange(other.handle_, nullptr)) {}
  Handle& operator=(Handle&& other) noexcept {
    std::swap(handle_, other.handle_);
    return *this;
  }
  ~Handle() {
    if (handle_) {
      ::CloseHandle(handle_);
    }
  }
  HANDLE get() const { return handle_; }
  explicit operator bool() const { return handle_ != nullptr; }

 private:
  HANDLE handle_ = nullptr;
};

inline Handle Duplicate(HANDLE process, DWORD access, bool inheritable) {
  HANDLE copy = nullptr;
  ::DuplicateHandle(::GetCurrentProcess(), process, ::GetCurrentProcess(),
                    &copy, access, inheritable, 0);
  return Handle(copy);
}

inline bool IsRunning(HANDLE process) {
  return ::WaitForSingleObject(process, 0) == WAIT_TIMEOUT;
}

inline std::optional<uint64_t> StartOf(HANDLE process) {
  FILETIME start, exit, kernel, user;
  if (!::GetProcessTimes(process, &start, &exit, &kernel, &user)) {
    return std::nullopt;
  }
  return (uint64_t{start.dwHighDateTime} << 32) | start.dwLowDateTime;
}

inline bool IsShell(HANDLE process) {
  std::wstring path(32768, L'\0');
  DWORD size = static_cast<DWORD>(path.size());
  if (!::QueryFullProcessImageNameW(process, 0, path.data(), &size)) {
    return false;
  }
  path.resize(size);
  return ::_wcsicmp(path.substr(path.find_last_of(L'\\') + 1).c_str(),
                    L"cmd.exe") == 0;
}

inline std::vector<DWORD> ChildIds(DWORD parent) {
  std::vector<DWORD> children;
  const Handle all(::CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0));
  if (!parent || !all) {
    return children;
  }
  PROCESSENTRY32W entry = {};
  entry.dwSize = sizeof(entry);
  for (BOOL more = ::Process32FirstW(all.get(), &entry); more;
       more = ::Process32NextW(all.get(), &entry)) {
    if (entry.th32ParentProcessID == parent &&
        ::_wcsicmp(entry.szExeFile, L"conhost.exe") != 0) {
      children.push_back(entry.th32ProcessID);
    }
  }
  return children;
}

inline std::vector<Handle> OpenChildren(HANDLE parent,
                                        const std::vector<DWORD>& listed) {
  std::vector<Handle> children;
  const std::optional<uint64_t> parent_start = StartOf(parent);
  if (listed.empty() || !parent_start) {
    return children;
  }
  for (DWORD id : listed) {
    Handle child(::OpenProcess(kHostAccess, FALSE, id));
    const std::optional<uint64_t> start =
        child ? StartOf(child.get()) : std::nullopt;
    if (start && *start >= *parent_start) {
      children.push_back(std::move(child));
    }
  }
  const std::vector<DWORD> still = ChildIds(::GetProcessId(parent));
  std::erase_if(children, [&still](const Handle& child) {
    return std::ranges::find(still, ::GetProcessId(child.get())) ==
           still.end();
  });
  return children;
}

inline std::vector<Handle> ChildrenOf(HANDLE parent) {
  return OpenChildren(parent, ChildIds(::GetProcessId(parent)));
}

inline void EndChildrenOf(HANDLE shell) {
  for (const Handle& started : ChildrenOf(shell)) {
    ::TerminateProcess(started.get(), kEndedExitCode);
  }
}

inline void End(HANDLE host) {
  const bool shell = IsShell(host);
  if (!IsRunning(host)) {
    return;
  }
  if (shell) {
    EndChildrenOf(host);
  }
  ::TerminateProcess(host, kEndedExitCode);
  if (shell) {
    ::WaitForSingleObject(host, kTimeToFinishMs);
    EndChildrenOf(host);
  }
}

inline void EndAfterQuit(HANDLE browser, const std::vector<HANDLE>& hosts) {
  ::WaitForSingleObject(browser, INFINITE);
  const ULONGLONG end = ::GetTickCount64() + kTimeToFinishMs;
  for (HANDLE host : hosts) {
    const ULONGLONG now = ::GetTickCount64();
    ::WaitForSingleObject(host,
                          now < end ? static_cast<DWORD>(end - now) : 0);
  }
  for (HANDLE host : hosts) {
    End(host);
  }
}

inline std::wstring HandleText(HANDLE handle) {
  return std::to_wstring(reinterpret_cast<uintptr_t>(handle));
}

inline std::vector<HANDLE> HandlesFrom(const std::wstring& text) {
  std::vector<HANDLE> handles;
  uintptr_t value = 0;
  bool digits = false;
  for (wchar_t c : text + L",") {
    if (c >= L'0' && c <= L'9') {
      value = value * 10 + static_cast<uintptr_t>(c - L'0');
      digits = true;
    } else if (c == L',' && digits && value) {
      handles.push_back(reinterpret_cast<HANDLE>(value));
      value = 0;
      digits = false;
    } else {
      return {};
    }
  }
  return handles;
}

inline int Run(const std::wstring& browser, const std::wstring& hosts) {
  const std::vector<HANDLE> browsers = HandlesFrom(browser);
  const std::vector<HANDLE> all = HandlesFrom(hosts);
  if (browsers.size() != 1 || all.empty() || !::GetProcessId(browsers[0])) {
    return 1;
  }
  EndAfterQuit(browsers[0], all);
  return 0;
}

class Started {
 public:
  void Add(HANDLE host) {
    std::erase_if(hosts_,
                  [](const Handle& known) { return !IsRunning(known.get()); });
    if (Handle copy = Duplicate(host, kHostAccess, false)) {
      hosts_.push_back(std::move(copy));
    }
  }

  size_t followed() const { return hosts_.size(); }

  std::vector<Handle> InheritableRunning() const {
    std::vector<Handle> running;
    for (const Handle& host : hosts_) {
      if (IsRunning(host.get())) {
        if (Handle copy = Duplicate(host.get(), kHostAccess, true)) {
          running.push_back(std::move(copy));
        }
      }
    }
    return running;
  }

 private:
  std::vector<Handle> hosts_;
};

inline std::wstring Wide(const char* ascii) {
  const std::string text(ascii);
  return std::wstring(text.begin(), text.end());
}

inline bool StartHelper(const std::wstring& program,
                        const std::vector<Handle>& hosts) {
  const Handle browser =
      Duplicate(::GetCurrentProcess(),
                SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, true);
  if (hosts.empty() || !browser) {
    return false;
  }
  std::vector<HANDLE> inherited = {browser.get()};
  std::wstring named;
  for (const Handle& host : hosts) {
    inherited.push_back(host.get());
    named += (named.empty() ? L"" : L",") + HandleText(host.get());
  }
  const std::wstring command =
      L"\"" + program + L"\" --type=" + Wide(kProcessType) + L" --" +
      Wide(kBrowserSwitch) + L"=" + HandleText(browser.get()) + L" --" +
      Wide(kHostsSwitch) + L"=" + named + L" /prefetch:8";

  SIZE_T size = 0;
  ::InitializeProcThreadAttributeList(nullptr, 1, 0, &size);
  std::vector<unsigned char> storage(size);
  STARTUPINFOEXW startup = {};
  startup.StartupInfo.cb = sizeof(startup);
  startup.StartupInfo.dwFlags = STARTF_FORCEOFFFEEDBACK;
  startup.lpAttributeList =
      reinterpret_cast<LPPROC_THREAD_ATTRIBUTE_LIST>(storage.data());
  if (!::InitializeProcThreadAttributeList(startup.lpAttributeList, 1, 0,
                                           &size)) {
    return false;
  }
  bool started = false;
  if (::UpdateProcThreadAttribute(
          startup.lpAttributeList, 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
          inherited.data(), inherited.size() * sizeof(HANDLE), nullptr,
          nullptr)) {
    std::wstring folder(MAX_PATH, L'\0');
    folder.resize(::GetSystemDirectoryW(folder.data(), MAX_PATH));
    for (DWORD leave_job : {DWORD{CREATE_BREAKAWAY_FROM_JOB}, DWORD{0}}) {
      std::wstring line = command;
      PROCESS_INFORMATION process = {};
      if (::CreateProcessW(program.c_str(), line.data(), nullptr, nullptr, TRUE,
                           EXTENDED_STARTUPINFO_PRESENT | leave_job, nullptr,
                           folder.c_str(), &startup.StartupInfo, &process)) {
        ::CloseHandle(process.hThread);
        ::CloseHandle(process.hProcess);
        started = true;
        break;
      }
    }
  }
  ::DeleteProcThreadAttributeList(startup.lpAttributeList);
  return started;
}

}

#endif
