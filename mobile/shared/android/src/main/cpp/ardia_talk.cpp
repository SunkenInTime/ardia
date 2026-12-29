#include <dlfcn.h>
#include <jni.h>
#include <unistd.h>

#include <atomic>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <mutex>
#include <string>
#include <vector>

namespace {

struct PttsHandle;

struct PttsResult {
  uint32_t frames;
  size_t samples;
  double ttfa_ms;
  double total_ms;
};

using FrameFn = bool (*)(const float*, size_t, void*);
using NewFn = PttsHandle* (*)(const char*, uint32_t, const char*);
using SpeakFn = bool (*)(PttsHandle*, const char*, FrameFn, void*, PttsResult*);
using VoicesFn = const char* (*)(const PttsHandle*);
using SetVoiceFn = bool (*)(PttsHandle*, const char*);
using LastErrorFn = const char* (*)(const PttsHandle*);
using FreeFn = void (*)(PttsHandle*);

constexpr uint32_t kUnitCpu = 0;
constexpr size_t kMaxVoiceBlock = 1 << 20;
constexpr size_t kMaxMessage = 1024;

struct Library {
  NewFn create = nullptr;
  SpeakFn speak = nullptr;
  VoicesFn voices = nullptr;
  SetVoiceFn setVoice = nullptr;
  LastErrorFn lastError = nullptr;
  FreeFn release = nullptr;
  std::string problem;
};

template <typename T>
bool bind(void* image, const char* name, T& slot, std::string& problem) {
  slot = reinterpret_cast<T>(dlsym(image, name));
  if (!slot && problem.empty()) problem = std::string("libptts_ffi.so has no ") + name;
  return slot != nullptr;
}

const Library& library() {
  static const Library loaded = [] {
    Library found;
    void* image = dlopen("libptts_ffi.so", RTLD_NOW | RTLD_LOCAL);
    if (!image) {
      const char* reason = dlerror();
      found.problem = std::string("libptts_ffi.so did not load: ") + (reason ? reason : "unknown reason");
      return found;
    }
    bind(image, "ptts_new", found.create, found.problem);
    bind(image, "ptts_speak", found.speak, found.problem);
    bind(image, "ptts_voices", found.voices, found.problem);
    bind(image, "ptts_set_voice", found.setVoice, found.problem);
    bind(image, "ptts_last_error", found.lastError, found.problem);
    bind(image, "ptts_free", found.release, found.problem);
    return found;
  }();
  return loaded;
}

struct Engine {
  PttsHandle* handle = nullptr;
  std::mutex busy;
  std::atomic<bool> closing{false};
  std::atomic<pid_t> speaker{0};
};

struct Call {
  JNIEnv* env;
  jobject sink;
  jmethodID onAudio;
  Engine* engine;
  pid_t thread;
  bool stopped = false;
  bool wrongThread = false;
};

std::string ascii(const char* text) {
  std::string out;
  if (!text) return out;
  for (size_t i = 0; text[i] != '\0' && out.size() < kMaxMessage; i++) {
    unsigned char c = static_cast<unsigned char>(text[i]);
    out.push_back(c >= 0x20 && c < 0x7f ? static_cast<char>(c) : '?');
  }
  return out;
}

void throwState(JNIEnv* env, const std::string& message) {
  if (env->ExceptionCheck()) return;
  jclass type = env->FindClass("java/lang/IllegalStateException");
  if (type) env->ThrowNew(type, ascii(message.c_str()).c_str());
}

bool bytes(JNIEnv* env, jbyteArray array, std::string& out) {
  if (!array) return false;
  jsize length = env->GetArrayLength(array);
  out.assign(static_cast<size_t>(length), '\0');
  if (length > 0) env->GetByteArrayRegion(array, 0, length, reinterpret_cast<jbyte*>(out.data()));
  if (env->ExceptionCheck()) return false;
  return out.find('\0') == std::string::npos;
}

Engine* engineOf(JNIEnv* env, jlong pointer) {
  if (pointer == 0) {
    throwState(env, "Phonon is closed");
    return nullptr;
  }
  Engine* engine = reinterpret_cast<Engine*>(static_cast<intptr_t>(pointer));
  if (engine->closing.load()) {
    throwState(env, "Phonon is closing");
    return nullptr;
  }
  return engine;
}

bool onFrame(const float* pcm, size_t count, void* user) noexcept {
  Call* call = static_cast<Call*>(user);
  if (gettid() != call->thread) {
    call->wrongThread = true;
    call->stopped = true;
    return false;
  }
  JNIEnv* env = call->env;
  if (env->ExceptionCheck() || call->engine->closing.load()) {
    call->stopped = true;
    return false;
  }
  if (count == 0) return true;
  if (!pcm || count > static_cast<size_t>(INT32_MAX)) {
    call->stopped = true;
    return false;
  }
  jfloatArray chunk = env->NewFloatArray(static_cast<jsize>(count));
  if (!chunk) {
    call->stopped = true;
    return false;
  }
  env->SetFloatArrayRegion(chunk, 0, static_cast<jsize>(count), pcm);
  jboolean keep = env->ExceptionCheck() ? JNI_FALSE : env->CallBooleanMethod(call->sink, call->onAudio, chunk);
  env->DeleteLocalRef(chunk);
  if (env->ExceptionCheck() || keep != JNI_TRUE) {
    call->stopped = true;
    return false;
  }
  return true;
}

}

extern "C" JNIEXPORT jstring JNICALL Java_com_ardia_talk_Phonon_nativeProblem(JNIEnv* env, jclass) {
  const Library& lib = library();
  if (lib.problem.empty()) return nullptr;
  return env->NewStringUTF(ascii(lib.problem.c_str()).c_str());
}

extern "C" JNIEXPORT jlong JNICALL Java_com_ardia_talk_Phonon_nativeLoad(JNIEnv* env, jclass, jbyteArray dirBytes, jbyteArray languageBytes, jint threads) {
  const Library& lib = library();
  if (!lib.problem.empty()) {
    throwState(env, lib.problem);
    return 0;
  }
  std::string dir, language;
  if (!bytes(env, dirBytes, dir) || !bytes(env, languageBytes, language) || dir.empty() || language.empty()) {
    throwState(env, "Phonon needs a model folder and a language");
    return 0;
  }
  static std::once_flag threadsSet;
  std::call_once(threadsSet, [threads] {
    if (threads > 0 && threads <= 64) setenv("RAYON_NUM_THREADS", std::to_string(threads).c_str(), 0);
  });
  PttsHandle* handle = lib.create(dir.c_str(), kUnitCpu, language.c_str());
  if (!handle) {
    throwState(env, std::string("Phonon did not load: ") + (lib.lastError(nullptr) ? lib.lastError(nullptr) : "no reason given"));
    return 0;
  }
  Engine* engine = new Engine();
  engine->handle = handle;
  return static_cast<jlong>(reinterpret_cast<intptr_t>(engine));
}

extern "C" JNIEXPORT jbyteArray JNICALL Java_com_ardia_talk_Phonon_nativeVoices(JNIEnv* env, jclass, jlong pointer) {
  Engine* engine = engineOf(env, pointer);
  if (!engine) return nullptr;
  std::unique_lock<std::mutex> held(engine->busy, std::try_to_lock);
  if (!held.owns_lock()) {
    throwState(env, "Phonon is busy");
    return nullptr;
  }
  const char* block = library().voices(engine->handle);
  std::vector<char> copy;
  if (block) {
    size_t i = 0;
    while (i + 1 < kMaxVoiceBlock && !(block[i] == '\0' && (i == 0 || block[i - 1] == '\0'))) i++;
    copy.assign(block, block + i);
  }
  jbyteArray out = env->NewByteArray(static_cast<jsize>(copy.size()));
  if (out && !copy.empty()) env->SetByteArrayRegion(out, 0, static_cast<jsize>(copy.size()), reinterpret_cast<const jbyte*>(copy.data()));
  return out;
}

extern "C" JNIEXPORT void JNICALL Java_com_ardia_talk_Phonon_nativeSetVoice(JNIEnv* env, jclass, jlong pointer, jbyteArray nameBytes) {
  Engine* engine = engineOf(env, pointer);
  if (!engine) return;
  std::string name;
  if (!bytes(env, nameBytes, name) || name.empty()) {
    throwState(env, "Phonon needs a voice name");
    return;
  }
  std::unique_lock<std::mutex> held(engine->busy, std::try_to_lock);
  if (!held.owns_lock()) {
    throwState(env, "Phonon is busy");
    return;
  }
  if (!library().setVoice(engine->handle, name.c_str())) {
    const char* reason = library().lastError(engine->handle);
    throwState(env, std::string("Phonon could not switch voices: ") + (reason ? reason : "no reason given"));
  }
}

extern "C" JNIEXPORT jdoubleArray JNICALL Java_com_ardia_talk_Phonon_nativeSpeak(JNIEnv* env, jclass, jlong pointer, jbyteArray textBytes, jobject sink) {
  Engine* engine = engineOf(env, pointer);
  if (!engine) return nullptr;
  std::string text;
  if (!bytes(env, textBytes, text) || !sink) {
    throwState(env, "Phonon needs text without NUL characters and a sink");
    return nullptr;
  }
  jclass sinkType = env->GetObjectClass(sink);
  jmethodID onAudio = sinkType ? env->GetMethodID(sinkType, "onAudio", "([F)Z") : nullptr;
  if (sinkType) env->DeleteLocalRef(sinkType);
  if (!onAudio) {
    throwState(env, "Phonon's sink has no onAudio(float[])");
    return nullptr;
  }
  std::unique_lock<std::mutex> held(engine->busy, std::try_to_lock);
  if (!held.owns_lock()) {
    throwState(env, "Phonon is already speaking");
    return nullptr;
  }
  Call call{env, sink, onAudio, engine, gettid(), false, false};
  engine->speaker.store(call.thread);
  PttsResult result{};
  bool ok = library().speak(engine->handle, text.c_str(), onFrame, &call, &result);
  engine->speaker.store(0);
  if (env->ExceptionCheck()) return nullptr;
  if (call.wrongThread) {
    throwState(env, "Phonon called back on another thread");
    return nullptr;
  }
  if (!ok && !call.stopped) {
    const char* reason = library().lastError(engine->handle);
    throwState(env, std::string("Phonon could not speak: ") + (reason ? reason : "no reason given"));
    return nullptr;
  }
  jdoubleArray out = env->NewDoubleArray(5);
  if (!out) return nullptr;
  const jdouble values[5] = {static_cast<jdouble>(result.frames), static_cast<jdouble>(result.samples), result.ttfa_ms, result.total_ms, call.stopped ? 1.0 : 0.0};
  env->SetDoubleArrayRegion(out, 0, 5, values);
  return out;
}

extern "C" JNIEXPORT void JNICALL Java_com_ardia_talk_Phonon_nativeFree(JNIEnv* env, jclass, jlong pointer) {
  if (pointer == 0) return;
  Engine* engine = reinterpret_cast<Engine*>(static_cast<intptr_t>(pointer));
  if (engine->speaker.load() == gettid()) {
    throwState(env, "Phonon can't be freed from inside its own audio callback");
    return;
  }
  if (engine->closing.exchange(true)) return;
  {
    std::lock_guard<std::mutex> held(engine->busy);
    library().release(engine->handle);
    engine->handle = nullptr;
  }
  delete engine;
}
