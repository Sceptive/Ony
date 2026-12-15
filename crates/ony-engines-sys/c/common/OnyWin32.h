/* SPDX-License-Identifier: GPL-2.0-or-later
 * Ony
 *
 * The few POSIX calls the C engines make (RDPCore.c, RDPProbe.c, RDPTestServer.c, VNCCore.c
 * and FakeVNCServer.c), on Windows, where MSVC has none of them: a mutex, a condition
 * variable, pthread_once, threads that are joined or detached (with the stack size asked
 * for), pthread_self, clock_gettime, usleep, and Winsock started once with a socket pair in
 * place of a pipe. Each is the Win32 call that does the same,
 * so the engine's own files keep mRemoteNXT's code and only include this in place of
 * <pthread.h> and <unistd.h>. Nothing else of pthreads is here: what the files do not use
 * is not offered.
 */

#ifndef ONY_WIN32_H
#define ONY_WIN32_H

#ifdef _WIN32

#include <winsock2.h>
#include <windows.h>
#include <errno.h>
#include <io.h>            // unlink, fileno
#include <limits.h>
#include <process.h>       // _beginthreadex
#include <stdint.h>
#include <stdlib.h>
#include <sys/utime.h>     // _utime, for the diagnostic log's dates
#include <time.h>

// Windows' own MAX_PATH is 260; the diagnostic log's paths are built in buffers of this size.
#ifndef PATH_MAX
#define PATH_MAX 4096
#endif

// MARK: Mutex: a slim reader/writer lock, taken exclusively.

typedef SRWLOCK pthread_mutex_t;
#define PTHREAD_MUTEX_INITIALIZER SRWLOCK_INIT

static inline int pthread_mutex_init(pthread_mutex_t *m, const void *attr) {
    (void)attr;
    InitializeSRWLock(m);
    return 0;
}
static inline int pthread_mutex_destroy(pthread_mutex_t *m) {
    (void)m;   // an SRW lock holds nothing to free
    return 0;
}
static inline int pthread_mutex_lock(pthread_mutex_t *m) {
    AcquireSRWLockExclusive(m);
    return 0;
}
static inline int pthread_mutex_unlock(pthread_mutex_t *m) {
    ReleaseSRWLockExclusive(m);
    return 0;
}

// MARK: Condition variable, waited on with the mutex above.

typedef CONDITION_VARIABLE pthread_cond_t;
#define PTHREAD_COND_INITIALIZER CONDITION_VARIABLE_INIT

static inline int pthread_cond_broadcast(pthread_cond_t *c) {
    WakeAllConditionVariable(c);
    return 0;
}

// MARK: Clocks. CLOCK_MONOTONIC from the performance counter, CLOCK_REALTIME from the C
// library's UTC time, which is what pthread_cond_timedwait's deadline is reckoned in.

typedef int clockid_t;
#define CLOCK_REALTIME 0
#define CLOCK_MONOTONIC 1

static inline int clock_gettime(clockid_t clock, struct timespec *ts) {
    if (clock == CLOCK_MONOTONIC) {
        LARGE_INTEGER frequency, counter;
        QueryPerformanceFrequency(&frequency);
        QueryPerformanceCounter(&counter);
        ts->tv_sec = (time_t)(counter.QuadPart / frequency.QuadPart);
        ts->tv_nsec = (long)((counter.QuadPart % frequency.QuadPart) * 1000000000LL / frequency.QuadPart);
        return 0;
    }
    return timespec_get(ts, TIME_UTC) == TIME_UTC ? 0 : -1;
}

/// Waits until the CLOCK_REALTIME `deadline`, as POSIX's call does: ETIMEDOUT once it passed.
static inline int pthread_cond_timedwait(pthread_cond_t *c, pthread_mutex_t *m, const struct timespec *deadline) {
    struct timespec now;
    clock_gettime(CLOCK_REALTIME, &now);
    long long ms = (long long)(deadline->tv_sec - now.tv_sec) * 1000 + (deadline->tv_nsec - now.tv_nsec) / 1000000;
    if (ms < 0) ms = 0;
    if (ms > 0x7FFFFFFF) ms = 0x7FFFFFFF;
    return SleepConditionVariableSRW(c, m, (DWORD)ms, 0) ? 0 : ETIMEDOUT;
}

// MARK: pthread_once: InitOnceExecuteOnce, which also makes a second caller wait.

typedef INIT_ONCE pthread_once_t;
#define PTHREAD_ONCE_INIT INIT_ONCE_STATIC_INIT

static BOOL CALLBACK ony_once_trampoline(PINIT_ONCE once, PVOID routine, PVOID *context) {
    (void)once;
    (void)context;
    ((void (*)(void))routine)();
    return TRUE;
}
static inline int pthread_once(pthread_once_t *once, void (*routine)(void)) {
    return InitOnceExecuteOnce(once, ony_once_trampoline, (PVOID)routine, NULL) ? 0 : EINVAL;
}

// MARK: Threads: _beginthreadex, so the C runtime is set up in them; the handle is the thread.

typedef HANDLE pthread_t;

// Only what is asked of a thread here: detached or not, and the size of its stack.
typedef struct {
    int detached;
    size_t stack_size;
} pthread_attr_t;
#define PTHREAD_CREATE_JOINABLE 0
#define PTHREAD_CREATE_DETACHED 1

static inline int pthread_attr_init(pthread_attr_t *a) {
    a->detached = 0;
    a->stack_size = 0;
    return 0;
}
static inline int pthread_attr_destroy(pthread_attr_t *a) {
    (void)a;
    return 0;
}
static inline int pthread_attr_setdetachstate(pthread_attr_t *a, int state) {
    a->detached = state == PTHREAD_CREATE_DETACHED;
    return 0;
}
static inline int pthread_attr_setstacksize(pthread_attr_t *a, size_t size) {
    a->stack_size = size;
    return 0;
}

/// Only ever printed, to tell threads apart in a log.
static inline void *pthread_self(void) {
    return (void *)(uintptr_t)GetCurrentThreadId();
}

struct ony_thread_start {
    void *(*routine)(void *);
    void *argument;
};

static unsigned __stdcall ony_thread_trampoline(void *start) {
    struct ony_thread_start s = *(struct ony_thread_start *)start;
    free(start);
    s.routine(s.argument);
    return 0;
}
static inline int pthread_create(pthread_t *thread, const pthread_attr_t *attr, void *(*routine)(void *),
                                 void *argument) {
    struct ony_thread_start *start = malloc(sizeof *start);
    if (!start) return ENOMEM;
    start->routine = routine;
    start->argument = argument;
    unsigned stack = attr ? (unsigned)attr->stack_size : 0;   // 0: the executable's default
    uintptr_t handle = _beginthreadex(NULL, stack, ony_thread_trampoline, start, 0, NULL);
    if (!handle) {
        free(start);
        return EAGAIN;
    }
    *thread = (HANDLE)handle;
    // Detached: the thread runs on, and the handle to it is not kept.
    if (attr && attr->detached) CloseHandle(*thread);
    return 0;
}
static inline int pthread_join(pthread_t thread, void **result) {
    if (result) *result = NULL;   // nothing here reads what a thread returned
    WaitForSingleObject(thread, INFINITE);
    CloseHandle(thread);
    return 0;
}
static inline int pthread_detach(pthread_t thread) {
    CloseHandle(thread);   // the thread runs on; only the handle to it goes
    return 0;
}

// MARK: strlcpy and strlcat, the BSD C library's (macOS has them, and glibc since 2.38):
// copy or append as much as fits, always end with a NUL, return the length wanted.

#include <string.h>

static inline size_t strlcpy(char *dst, const char *src, size_t size) {
    size_t length = strlen(src);
    if (size > 0) {
        size_t n = length < size - 1 ? length : size - 1;
        memcpy(dst, src, n);
        dst[n] = '\0';
    }
    return length;
}
static inline size_t strlcat(char *dst, const char *src, size_t size) {
    size_t used = strnlen(dst, size);
    if (used == size) return size + strlen(src);   // no NUL in dst: nothing fits
    return used + strlcpy(dst + used, src, size - used);
}

// MARK: Sockets: Winsock started once, and a connected pair of sockets in place of the
// pipe a thread is woken through (Winsock's select and poll take nothing but sockets).

static BOOL CALLBACK ony_winsock_once(PINIT_ONCE once, PVOID parameter, PVOID *context) {
    (void)once;
    (void)parameter;
    (void)context;
    WSADATA wsa;
    WSAStartup(MAKEWORD(2, 2), &wsa);
    return TRUE;
}
/// Starts Winsock for the process the first time it is called; without it every socket call
/// fails and no host name is found. Each file keeps its own once-flag, which is harmless:
/// WSAStartup counts, and the process ends with Winsock started.
static inline void ony_start_winsock(void) {
    static INIT_ONCE once = INIT_ONCE_STATIC_INIT;
    InitOnceExecuteOnce(&once, ony_winsock_once, NULL, NULL);
}

/// Two connected TCP sockets on 127.0.0.1, both non-blocking, the writing end ([1]) without
/// Nagle's delay. false, with both INVALID_SOCKET, if any step fails.
static inline BOOL ony_socket_pair(SOCKET pair[2]) {
    pair[0] = pair[1] = INVALID_SOCKET;
    SOCKET listener = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    if (listener == INVALID_SOCKET) return FALSE;
    struct sockaddr_in addr;
    memset(&addr, 0, sizeof addr);
    addr.sin_family = AF_INET;
    addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    int len = sizeof addr;
    BOOL ok = bind(listener, (struct sockaddr *)&addr, sizeof addr) == 0 &&
              getsockname(listener, (struct sockaddr *)&addr, &len) == 0 && listen(listener, 1) == 0;
    if (ok) {
        pair[1] = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
        ok = pair[1] != INVALID_SOCKET && connect(pair[1], (struct sockaddr *)&addr, sizeof addr) == 0;
    }
    if (ok) {
        pair[0] = accept(listener, NULL, NULL);
        ok = pair[0] != INVALID_SOCKET;
    }
    closesocket(listener);
    if (!ok) {
        if (pair[0] != INVALID_SOCKET) closesocket(pair[0]);
        if (pair[1] != INVALID_SOCKET) closesocket(pair[1]);
        pair[0] = pair[1] = INVALID_SOCKET;
        return FALSE;
    }
    u_long on = 1;
    BOOL noDelay = TRUE;
    ioctlsocket(pair[0], FIONBIO, &on);
    ioctlsocket(pair[1], FIONBIO, &on);
    setsockopt(pair[1], IPPROTO_TCP, TCP_NODELAY, (const char *)&noDelay, sizeof noDelay);
    return TRUE;
}

// MARK: usleep, to the millisecond, which is as fine as Windows sleeps.

static inline int usleep(unsigned int microseconds) {
    Sleep((microseconds + 999) / 1000);
    return 0;
}

#endif /* _WIN32 */
#endif /* ONY_WIN32_H */
