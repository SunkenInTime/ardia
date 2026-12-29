#pragma once
#include <cstddef>
#include <utility>
template <typename T>
class raw_ptr {
 public:
  raw_ptr() = default;
  raw_ptr(T* ptr) : ptr_(ptr) {}
  raw_ptr& operator=(T* ptr) {
    ptr_ = ptr;
    return *this;
  }
  T* get() const { return ptr_; }
  T* operator->() const { return ptr_; }
  operator T*() const { return ptr_; }

 private:
  T* ptr_ = nullptr;
};
