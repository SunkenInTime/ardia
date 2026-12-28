#ifndef ARDIA_WIN_SHUTDOWN_THREADS_H_
#define ARDIA_WIN_SHUTDOWN_THREADS_H_

namespace ardia_win {

void RaiseLowThreadsForShutdown();

void RaiseLowThreadsUntilNoneIsLeft();

void KeepThreadsRaisedWhileQuitting(void* process);

void RaiseHelpersIfTheIoThreadIsStuck(bool waiting);

}

#endif
