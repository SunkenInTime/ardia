// Copyright 2026 Ardia. Apache-2.0.

#ifndef CHROME_BROWSER_ARDIA_AC_IPC_HOST_H_
#define CHROME_BROWSER_ARDIA_AC_IPC_HOST_H_

#include "base/functional/callback_forward.h"

namespace ardia {

bool StartIpcHost(base::OnceClosure quit);

}

#endif
