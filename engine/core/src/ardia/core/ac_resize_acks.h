// Copyright 2026 Ardia. Apache-2.0.

#ifndef ARDIA_CORE_AC_RESIZE_ACKS_H_
#define ARDIA_CORE_AC_RESIZE_ACKS_H_

#include "base/functional/callback.h"
#include "base/time/time.h"

namespace content {
class WebContents;
}

namespace ardiacore {

using ResizeAcked = base::RepeatingCallback<void(base::TimeDelta)>;

void WatchResizeAcks(content::WebContents* contents, ResizeAcked acked);

}

#endif
