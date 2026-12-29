#ifndef ARDIA_CORE_AC_ENGINE_COUNTS_H_
#define ARDIA_CORE_AC_ENGINE_COUNTS_H_

namespace ardiacore {

enum class EngineCount {
  kKeptFrameHeld,
  kKeptFrameReleasedAtLimit,
  kKeptFrameReleasedUnderPressure,
  kMemorySaverKeptPageRearm,
};

void CountForApp(EngineCount count);

void InstallEngineCounts();

}

#endif
