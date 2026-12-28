#ifndef RESTORED_FORM_STATE_STAND_INS_H_
#define RESTORED_FORM_STATE_STAND_INS_H_

#include <cassert>
#include <chrono>
#include <cstdint>
#include <deque>
#include <functional>
#include <initializer_list>
#include <list>
#include <memory>
#include <optional>
#include <set>
#include <string>
#include <utility>
#include <vector>

#define CORE_EXPORT
#define DISALLOW_NEW() static_assert(true)
#define USING_FAST_MALLOC(type) static_assert(true)
#define DCHECK(condition) assert(condition)
#define DCHECK_EQ(a, b) assert((a) == (b))
#define DCHECK_GT(a, b) assert((a) > (b))
#define DEFINE_STATIC_LOCAL(type, name, arguments) static type& name = *new type arguments
#define FROM_HERE 0

namespace base {
using TimeDelta = std::chrono::milliseconds;
constexpr TimeDelta Milliseconds(int count) { return TimeDelta(count); }
}

using wtf_size_t = uint32_t;
using UChar = char16_t;
constexpr wtf_size_t kNotFound = static_cast<wtf_size_t>(-1);
inline bool IsAsciiLower(UChar ch) { return ch >= 'a' && ch <= 'z'; }

template <size_t N>
struct Literal {
  constexpr Literal(const char (&text)[N]) { std::copy(text, text + N, value); }
  char value[N];
};

class String {
 public:
  String() : null_(true) {}
  String(const char* text) : text_(text) {}
  String(std::string text) : text_(std::move(text)) {}
  template <Literal kText>
  static String FromLiteral() { return String(kText.value); }
  static String Number(uint64_t number) { return String(std::to_string(number)); }
  bool IsNull() const { return null_; }
  bool empty() const { return text_.empty(); }
  const std::string& text() const { return text_; }
  wtf_size_t Find(bool (*matches)(UChar)) const {
    for (size_t i = 0; i < text_.size(); ++i) {
      if (matches(static_cast<unsigned char>(text_[i]))) return i;
    }
    return kNotFound;
  }
  bool operator==(const String& other) const { return text_ == other.text_; }
  bool operator<(const String& other) const { return text_ < other.text_; }

 private:
  std::string text_;
  bool null_ = false;
};

class AtomicString : public String {
 public:
  AtomicString() = default;
  explicit AtomicString(const char* text) : String(text) {}
  explicit AtomicString(const String& text) : String(text) {}
  template <Literal kText>
  static AtomicString FromLiteral() { return AtomicString(kText.value); }
};

inline const String g_empty_string("");
inline std::optional<unsigned> StringToUintLoose(const String& text) {
  if (text.empty() || text.text()[0] < '0' || text.text()[0] > '9') return std::nullopt;
  return std::stoul(text.text());
}

class StringBuilder {
 public:
  void Append(const String& text) { text_ += text.text(); }
  void Append(const char* text) { text_ += text; }
  void Append(char ch) { text_ += ch; }
  void AppendNumber(unsigned number) { text_ += std::to_string(number); }
  String ToString() const { return String(text_); }
  AtomicString ToAtomicString() const { return AtomicString(String(text_)); }

 private:
  std::string text_;
};

template <class T, size_t = 0>
class Vector : public std::vector<T> {
 public:
  using std::vector<T>::vector;
  void ReserveInitialCapacity(size_t size) { this->reserve(size); }
  template <class Range>
  void append_range(const Range& range) { this->insert(this->end(), range.begin(), range.end()); }
};

template <class T>
class Deque : public std::deque<T> {
 public:
  T TakeFirst() {
    T first = std::move(this->front());
    this->pop_front();
    return first;
  }
};

template <class K, class V, class = void>
class HashMap {
 public:
  struct Entry {
    K key;
    V value;
  };
  using iterator = typename std::list<Entry>::iterator;
  using const_iterator = typename std::list<Entry>::const_iterator;
  struct AddResult {
    Entry* stored_value;
    bool is_new_entry;
  };
  iterator begin() { return entries_.begin(); }
  iterator end() { return entries_.end(); }
  const_iterator begin() const { return entries_.begin(); }
  const_iterator end() const { return entries_.end(); }
  template <class Key>
  iterator find(const Key& key) {
    auto it = begin();
    while (it != end() && !(it->key == key)) ++it;
    return it;
  }
  template <class Key>
  const_iterator find(const Key& key) const {
    auto it = begin();
    while (it != end() && !(it->key == key)) ++it;
    return it;
  }
  template <class Translator, class Data>
  iterator Find(const Data& data) {
    auto it = begin();
    while (it != end() && !Translator::Equal(it->key, data)) ++it;
    return it;
  }
  template <class Value>
  AddResult insert(const K& key, Value&& value) {
    auto it = find(key);
    if (it != end()) return {&*it, false};
    entries_.push_front({key, V(std::forward<Value>(value))});
    return {&entries_.front(), true};
  }
  void Set(const K& key, const V& value) { insert(key, value).stored_value->value = value; }
  void erase(iterator it) { entries_.erase(it); }
  template <class Key>
  void erase(const Key& key) {
    auto it = find(key);
    if (it != end()) entries_.erase(it);
  }
  bool empty() const { return entries_.empty(); }
  void clear() { entries_.clear(); }

 private:
  std::list<Entry> entries_;
};

template <class T>
class Member {
 public:
  Member(T* pointer = nullptr) : pointer_(pointer) {}
  Member(T& target) : pointer_(&target) {}
  T* Get() const { return pointer_; }
  operator T*() const { return pointer_; }
  T* operator->() const { return pointer_; }
  T& operator*() const { return *pointer_; }

 private:
  T* pointer_;
};
template <class T>
using WeakMember = Member<T>;
template <class T>
class GarbageCollected {};
template <class T, class... Args>
T* MakeGarbageCollected(Args&&... args) { return new T(std::forward<Args>(args)...); }
template <class T>
T* WrapPersistent(T* pointer) { return pointer; }
template <class T, size_t N = 0>
using HeapVector = Vector<T>;
template <class K, class V>
using HeapHashMap = HashMap<K, V>;
template <class T>
class HeapHashSet {
 public:
  struct AddResult { bool is_new_entry; };
  template <class Value>
  AddResult insert(Value* value) { return {seen_.insert(value).second}; }

 private:
  std::set<const void*> seen_;
};

namespace blink {

class Document;
class HTMLFormElement;
struct HTMLInputElement;
class FormControlState;
class FormController;

struct Visitor {
  template <class T>
  void Trace(const T&) const {}
};
struct ContainerNode {
  Document* document = nullptr;
  Document& GetDocument() const { return *document; }
};

namespace html_names {
inline constexpr int kFormAttr = 1;
inline constexpr int kReadonlyAttr = 2;
inline constexpr int kActionAttr = 3;
}
namespace input_type_names {
inline const AtomicString kFile("file");
}

struct KURL {
  bool empty = true;
  bool IsEmpty() const { return empty; }
  void SetQuery(const String&) {}
  String GetString() const { return String(); }
};

struct Element : ContainerNode {
  virtual ~Element() = default;
};
struct HTMLElement : Element {
  bool disabled = false;
  bool readonly = false;
  bool focused = false;
  AtomicString tag{"x-field"};
  bool FastHasAttribute(int name) const { return name == html_names::kReadonlyAttr && readonly; }
  bool IsDisabledFormControl() const { return disabled; }
  bool HasFocusWithin() const { return focused; }
  bool isConnected() const { return true; }
  const AtomicString& localName() const { return tag; }
};

class ListedElement {
 public:
  using List = Vector<Member<ListedElement>>;
  virtual ~ListedElement() = default;
  static ListedElement* From(Element& element) { return dynamic_cast<ListedElement*>(&element); }
  virtual const HTMLElement& ToHTMLElement() const = 0;
  virtual HTMLElement& ToHTMLElement() = 0;
  virtual bool IsElementInternals() const { return false; }
  virtual bool ClassSupportsStateRestore() const { return true; }
  virtual bool ShouldSaveAndRestoreFormControlState() const { return kept; }
  virtual FormControlState SaveFormControlState() const = 0;
  virtual void RestoreFormControlState(const FormControlState&) = 0;
  void NotifyFormStateChanged();
  HTMLFormElement* Form() const { return form; }
  const AtomicString& GetName() const { return name; }
  HTMLFormElement* form = nullptr;
  AtomicString name;
  bool kept = true;
};
struct HTMLFormElement : HTMLElement {
  ListedElement::List controls;
  const ListedElement::List& ListedElements() const { return controls; }
  KURL GetURLAttributeAsKURL(int) const { return {}; }
};
struct HTMLFormControlElement : HTMLElement, ListedElement {
  AtomicString control_type{"text"};
  const AtomicString& type() const { return control_type; }
  const HTMLElement& ToHTMLElement() const override { return *this; }
  HTMLElement& ToHTMLElement() override { return *this; }
};
struct HTMLFormControlElementWithState : HTMLFormControlElement {
  bool edited = false;
  bool UserHasEditedTheField() const { return edited; }
};
enum class TextFieldEventBehavior { kDispatchNoEvent, kDispatchInputAndChangeEvent };
enum class WebAutofillState { kNotFilled };
struct CSSSelector {
  enum PseudoType { kPseudoChecked };
};
struct AXObjectCache {
  void CheckedStateChanged(Element*) {}
};
struct LayoutObject : ContainerNode {};
struct InputType {
  void WillUpdateCheckedness(bool) {}
  bool ShouldSendChangeEventAfterCheckedChanged() const { return true; }
};
struct RadioButtonGroupScope {
  std::vector<HTMLInputElement*> buttons;
  void UpdateCheckedState(HTMLInputElement*);
};
struct HTMLInputElement : HTMLFormControlElementWithState {
  static Vector<String> FilesFromFileInputFormControlState(const FormControlState&) { return {}; }
  bool Checked() const { return is_checked_; }
  void SetChecked(bool, TextFieldEventBehavior = TextFieldEventBehavior::kDispatchNoEvent,
                  WebAutofillState = WebAutofillState::kNotFilled);
  RadioButtonGroupScope* GetRadioButtonGroupScope() const { return group; }
  LayoutObject* GetLayoutObject() const { return nullptr; }
  void SetAutofillState(WebAutofillState) {}
  void InvalidateIfHasEffectiveAppearance() {}
  void SetNeedsValidityCheck() {}
  void DispatchInputEvent() {}
  void PseudoStateChanged(CSSSelector::PseudoType) {}
  RadioButtonGroupScope* group = nullptr;
  std::unique_ptr<InputType> input_type_ = std::make_unique<InputType>();
  bool is_checked_ = false;
  bool dirty_checkedness_ = false;
};
inline void RadioButtonGroupScope::UpdateCheckedState(HTMLInputElement* changed) {
  if (!changed->Checked()) return;
  for (HTMLInputElement* button : buttons) {
    if (button != changed) button->SetChecked(false);
  }
}
struct ElementInternals : ListedElement {
  virtual const HTMLElement& Target() const = 0;
};
template <class T, class U>
const T* DynamicTo(const U& value) { return dynamic_cast<const T*>(&value); }
template <class T, class U>
const T& To(const U& value) { return dynamic_cast<const T&>(value); }

struct CustomElement {
  static bool IsValidName(const AtomicString& name) { return name.text().find('-') != std::string::npos; }
};
struct EventQueueScope {
  EventQueueScope() {}
};

struct ControlKeyData {
  const AtomicString& name;
  const AtomicString& type;
};
class ControlKey {
 public:
  ControlKey(const AtomicString& name, const AtomicString& type) : name_(name), type_(type) {}
  const AtomicString& GetName() const { return name_; }
  const AtomicString& GetType() const { return type_; }
  bool operator==(const ControlKey& other) const { return name_ == other.name_ && type_ == other.type_; }

 private:
  AtomicString name_;
  AtomicString type_;
};
using ControlKeyHashTraits = void;
struct ControlKeyTranslator {
  static bool Equal(const ControlKey& key, const ControlKeyData& data) {
    return key.GetName() == data.name && key.GetType() == data.type;
  }
};

enum class TaskType { kInternalLoading, kInternalDefault };
template <class C>
std::function<void()> BindOnce(void (C::*method)(), C* target) {
  return [=] { (target->*method)(); };
}
struct TaskRunner {
  std::vector<std::function<void()>> tasks;
  void PostTask(int, std::function<void()> task) { tasks.push_back(std::move(task)); }
  void PostDelayedTask(int, std::function<void()> task, base::TimeDelta delay) {
    assert(delay <= base::Milliseconds(100));
    tasks.push_back(std::move(task));
  }
};
struct DocumentLoader {
  KURL unreachable;
  const KURL& UnreachableURL() const { return unreachable; }
};
struct LocalFrameClient {
  std::function<void()> report;
  bool waiting = false;
  int waits = 0;
  void NotifyCurrentHistoryItemChanged() {
    waiting = false;
    report();
  }
  void DidUpdateCurrentHistoryItem() {
    waits += !waiting;
    waiting = true;
  }
  void WaitASecond() {
    if (waiting) NotifyCurrentHistoryItemChanged();
  }
};
struct LocalFrame {
  LocalFrameClient client;
  LocalFrameClient* Client() { return &client; }
};
class Document {
 public:
  DocumentLoader loader;
  DocumentLoader* Loader() { return &loader; }
  LocalFrame frame;
  LocalFrame* GetFrame() { return &frame; }
  std::vector<Element*> elements;
  bool finished = false;
  bool active = true;
  TaskRunner runner;
  TaskRunner reports;
  FormController* form_controller = nullptr;
  FormController& EnsureFormController();
  bool HasFinishedParsing() const { return finished; }
  bool IsActive() const { return active; }
  AXObjectCache* ExistingAXObjectCache() const { return nullptr; }
  uint64_t DomTreeVersion() const { return elements.size(); }
  TaskRunner* GetTaskRunner(TaskType type) { return type == TaskType::kInternalLoading ? &runner : &reports; }
};
template <class T>
struct Traversal {
  struct Range {
    std::vector<Element*>& elements;
    struct Iterator {
      std::vector<Element*>::iterator at;
      Element& operator*() const { return **at; }
      Iterator& operator++() { ++at; return *this; }
      bool operator!=(const Iterator& other) const { return at != other.at; }
    };
    Iterator begin() const { return {elements.begin()}; }
    Iterator end() const { return {elements.end()}; }
  };
  static Range DescendantsOf(Document& document) { return {document.elements}; }
};

}

#endif
