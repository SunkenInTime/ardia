#pragma once
#include <cstdint>

using HANDLE = void*;
using DWORD = uint32_t;

inline const HANDLE INVALID_HANDLE_VALUE = reinterpret_cast<HANDLE>(-1);
inline constexpr DWORD GENERIC_READ = 0x80000000;
inline constexpr DWORD GENERIC_WRITE = 0x40000000;
inline constexpr DWORD FILE_SHARE_READ = 1;
inline constexpr DWORD FILE_SHARE_WRITE = 2;
inline constexpr DWORD FILE_SHARE_DELETE = 4;
inline constexpr DWORD OPEN_EXISTING = 3;
inline constexpr DWORD SECURITY_SQOS_PRESENT = 0x00100000;
inline constexpr DWORD SECURITY_IDENTIFICATION = 0x00010000;
inline constexpr DWORD ERROR_FILE_NOT_FOUND = 2;
inline constexpr DWORD ERROR_PIPE_BUSY = 231;

HANDLE CreateFileW(const wchar_t* name, DWORD access, DWORD share, void* security, DWORD disposition, DWORD flags, HANDLE templated);
DWORD GetLastError();
